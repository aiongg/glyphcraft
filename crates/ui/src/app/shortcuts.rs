//! The user's keyboard shortcuts in the window. The overrides live in the settings
//! (`glyphcraft_engine::shortcuts`); [`refresh`] hands them to the catalog when they change, so the keys, the menus, the
//! tooltips, the command palette and `ui.menu.list` follow at once. [`window_commands`] is what the engine's shortcut
//! commands list beside its own.
//!
//! A shortcut of a macro or a filter module ([`ModuleKey`]) is a definition of its own in the catalog, so the keymap
//! hears its keys and its menu row shows them; what the keys run is what `shortcuts.resolve` answers ([`module_command`]).
//!
//! Fixed keys are listed and reported as conflicts, and cannot be changed: the tools' letters, the keys an area takes
//! (`shell::commands::SCOPED_KEYS`) and the numbered keys. Rows: `shortcuts.custom`, `shortcuts.oneRegistry`.

use craft::keymap::MAX_KEY;
use craft::keymap::keymap::Overrides;
use craft::ui::runtime::commands::{Binding, CommandDef, CommandRef, Scope};
use glyphcraft_engine::shortcuts::{Chord, Custom, Place, WindowCommand, arg_name, arg_params, resolve};
use glyphcraft_tools::{Key, KeyEvent, Modifiers};

use super::GlyphCraftApp;
use super::catalog::{Kind, TOOL_PREFIX, kind};
use crate::shell::commands::{MODULES, SCOPED_KEYS, find};
use crate::shell::{getters, numbered_keys};

/// The section the tools' letters are listed under.
pub const TOOLS_SECTION: &str = "Tools";
/// The section the keys of one area are listed under.
const AREA_SECTION: &str = "Keys of one area";
/// Most shortcuts of macros and filter modules the keymap gets: it leaves out definitions past its own limit, and the
/// commands and tools need theirs.
const MAX_MODULE_KEYS: usize = 1024;

/// The shell commands, the tools' letters, the areas' keys and the numbered keys.
pub fn window_commands() -> Vec<WindowCommand> {
    let shell = MODULES.iter().flat_map(|m| m.commands.iter()).filter(|c| !matches!(kind(c.id), Kind::Tool(_)) && getters::find(c.id).is_none());
    let mut out: Vec<WindowCommand> = shell
        .map(|c| WindowCommand {
            id: c.id.to_string(),
            label: c.label.to_string(),
            section: c.menu.join(" › "),
            menu: !c.menu.is_empty(),
            shortcut: c.shortcut.map(str::to_string),
            fixed: false,
        })
        .collect();
    let fixed = |id: String, label: &str, section: &str, shortcut: &str| WindowCommand {
        id,
        label: label.to_string(),
        section: section.to_string(),
        menu: false,
        shortcut: Some(shortcut.to_string()),
        fixed: true,
    };
    out.extend(glyphcraft_tools::TOOLS.iter().map(|t| fixed(format!("{TOOL_PREFIX}{}", t.id), t.label, TOOLS_SECTION, t.shortcut)));
    let numbered = numbered_keys::all();
    // The first of a numbered series is listed with the series.
    // The engine lists its own commands' keys itself.
    let scoped = SCOPED_KEYS.iter().filter(|(id, _)| !numbered.iter().any(|n| n.command.id == *id) && glyphcraft_engine::find_command(id).is_none());
    out.extend(scoped.map(|(id, key)| fixed((*id).to_string(), find(id).map_or(*id, |(_, c)| c.label), AREA_SECTION, key)));
    out.extend(numbered.iter().map(|n| fixed(n.command.id.clone(), &n.label, AREA_SECTION, &n.shortcut)));
    out
}

/// The user's shortcut of a macro or a filter module.
#[derive(Clone, Debug, PartialEq)]
pub struct ModuleKey {
    /// The command with the parameters that name the macro or module.
    pub command: CommandRef,
    pub chord: Chord,
    /// The id of its definition in the catalog.
    id: String,
    /// The macro's path or the module's id.
    label: String,
}

impl ModuleKey {
    /// Whether the catalog fires this shortcut's definition under `id`.
    pub fn is(&self, id: &str) -> bool {
        self.id == id
    }

    /// Its definition; `None` for a combination the keymap cannot read.
    pub fn definition(&self) -> Option<CommandDef> {
        let binding = Binding::parse(&self.chord.text()).ok()?;
        Some(CommandDef::new(CommandRef::new(self.id.clone()), self.label.clone(), Scope::app()).with_default(binding))
    }
}

/// The shortcuts of macros and filter modules in `custom`.
pub fn module_keys(custom: &Custom) -> Vec<ModuleKey> {
    let entries = custom.entries().filter_map(|(command, arg, chord)| Some((command, arg?, chord?)));
    let keys = entries.take(MAX_MODULE_KEYS).enumerate().filter_map(|(at, (command, arg, chord))| {
        let command = CommandRef::with_params(command, arg_params(command, arg)?);
        // The keymap finds the keys of a menu row by the command's binding key. It takes no longer key than MAX_KEY:
        // such a macro has a short id, which runs it but shows no keys in its row.
        let key = command.key();
        let id = if key.len() <= MAX_KEY { key } else { format!("{}#{at}", command.id) };
        Some(ModuleKey { command, id, label: arg_name(arg).to_string(), chord })
    });
    keys.collect()
}

/// The text of the key `name` held with `mods`, in the engine's shortcut notation (`Cmd+Alt+Shift+A`).
pub fn chord_text(name: &str, mods: Modifiers) -> String {
    let mut text = String::new();
    for (on, word) in [(mods.cmd, "Cmd+"), (mods.ctrl, "Ctrl+"), (mods.alt, "Alt+"), (mods.shift, "Shift+")] {
        if on {
            text.push_str(word);
        }
    }
    text.push_str(name);
    text
}

/// The combination of a key as the tools get it.
fn chord_of(ev: &KeyEvent) -> Option<Chord> {
    let mut buffer = [0u8; 4];
    let name = match ev.key {
        Key::Char(c) => &*c.encode_utf8(&mut buffer),
        Key::Left => "Left",
        Key::Right => "Right",
        Key::Up => "Up",
        Key::Down => "Down",
        Key::Return => "Enter",
        Key::Delete => "Delete",
        Key::Backspace => "Backspace",
        Key::Tab => "Tab",
        Key::Escape => "Escape",
        Key::Space => "Space",
        Key::Home => "Home",
        Key::End => "End",
    };
    Chord::parse(&chord_text(name, ev.mods)).ok()
}

/// The macro or filter module whose shortcut is `chord`, with the parameters that name it, when the combination runs it
/// where the window is: another command the user gave the combination comes first (`shortcuts::resolve`).
pub fn module_command(app: &GlyphCraftApp, chord: &Chord) -> Option<CommandRef> {
    let pressed = chord.pressed();
    if !app.catalog.module_keys().iter().any(|key| key.chord.pressed() == pressed) {
        return None;
    }
    pressed_command(app, chord).filter(|command| !command.params.is_null())
}

/// Why `command`, which a shortcut runs, does not run: it names a macro that the Macros folder lacks. A shortcut never runs a
/// file from elsewhere, for the settings can have it from anybody.
pub fn gone(app: &GlyphCraftApp, command: &CommandRef) -> Option<String> {
    let name = command.params.get("macro").filter(|_| command.id == "script.run")?;
    let found = name.as_str().is_some_and(|name| app.session.extensions().find_macro(name).is_some());
    (!found).then(|| format!("the Macros folder has no macro {name}, which this shortcut is for"))
}

/// The engine command `chord` runs where the window is (`shortcuts::resolve`).
pub fn pressed_command(app: &GlyphCraftApp, chord: &Chord) -> Option<CommandRef> {
    let place = if app.font_view_shows() {
        Place::FontView
    } else if crate::canvas::text::text_mode(&app.view) {
        Place::TextMode
    } else {
        Place::EditView
    };
    let found = resolve(chord, app.catalog.custom(), place, app.view.tool)?;
    Some(CommandRef::with_params(found.command, found.params.unwrap_or_default()))
}

/// The command that the key of `command` runs where the window is, when its own does not work there: Cmd+D copies glyphs in
/// Glyphs and turns again in Edit. The keymap gives the first command of a key. A numbered key runs no other command.
pub fn instead(app: &GlyphCraftApp, command: &CommandRef) -> Option<CommandRef> {
    if command.params.as_object().is_some_and(|params| !params.is_empty()) {
        return None;
    }
    let spec = glyphcraft_engine::find_command(&command.id)?;
    let text = app.catalog.shortcut(spec.id, spec.shortcut)?;
    pressed_command(app, &Chord::parse(&text).ok()?).filter(|other| other.id != command.id)
}

/// Whether the key of the engine command `id` runs another command where the window is, so that it is not shown with `id`.
pub fn taken(app: &GlyphCraftApp, id: &str) -> bool {
    !super::catalog::shortcut_works(id, app.font_view_shows(), app.view.tool) && instead(app, &CommandRef::new(id)).is_some()
}

/// Runs a macro or filter module as its menu row does. Returns the errors.
pub fn run_module(app: &mut GlyphCraftApp, command: CommandRef) -> Vec<String> {
    if let Some(why) = gone(app, &command) {
        return vec![why];
    }
    let result = match app.fired(command) {
        Ok(Some(msg)) => app.apply_msg(msg),
        Ok(None) => Ok(()),
        Err(error) => Err(error),
    };
    result.err().into_iter().collect()
}

/// A key press the canvas took that is the shortcut of a macro or a filter module: runs it and returns the errors.
/// `None` when it is not one. A release stays the tool's, which may have been held since before the modifiers.
pub fn canvas_key(app: &mut GlyphCraftApp, ev: &KeyEvent) -> Option<Vec<String>> {
    if !ev.pressed || app.catalog.module_keys().is_empty() {
        return None;
    }
    let command = module_command(app, &chord_of(ev)?)?;
    Some(run_module(app, command))
}

/// The overrides as the keymap takes them: the command's key to its combinations, none for a removed one. The shortcuts
/// of macros and filter modules are definitions ([`module_keys`]).
pub fn overrides(custom: &Custom) -> Overrides {
    let mut out = Overrides::new();
    for (id, chord) in custom.iter() {
        // Tools have fixed letters; no command writes an override of one.
        if matches!(kind(id), Kind::Tool(_)) {
            continue;
        }
        out.insert(id, chord.map(|c| vec![c.text()]).unwrap_or_default());
    }
    out
}

/// Hands the overrides to the catalog when the settings changed. Stored shortcuts that cannot be read are named in the
/// status line once.
pub fn refresh(app: &mut GlyphCraftApp) {
    let revision = app.session.settings().revision();
    if app.catalog.shortcuts_at() == Some(revision) {
        return;
    }
    let custom = Custom::of(app.session.settings());
    let notice = custom.problems().first().map(|problem| match custom.problems().len().saturating_sub(1) {
        0 => format!("A stored keyboard shortcut could not be read and was left out: {problem}"),
        n => format!("A stored keyboard shortcut could not be read and was left out: {problem} (and {n} more)"),
    });
    let problems_changed = custom.problems() != app.catalog.custom().problems();
    app.catalog.set_custom(revision, custom);
    if problems_changed && let Some(notice) = notice {
        log::warn!("{notice}");
        app.status = notice;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use craft::ui::testing::input::key_press;
    use egui::{Key, Modifiers};
    use glyphcraft_engine::settings::Reserved;
    use serde_json::{Value, json};

    use crate::testing::TestApp;

    /// Presses `key` and lets it go: the next press of a key still down is a repeat, which runs no shortcut.
    fn press(t: &mut TestApp, key: Key, mods: Modifiers) {
        t.frames.hold(mods);
        t.frame_with(vec![key_press(key, mods)]);
        t.frames.hold(Modifiers::NONE);
        t.frame_with(vec![egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
    }

    fn menu_shortcut(t: &mut TestApp, id: &str) -> Value {
        let menus = t.ok("ui.menu.list", json!({}));
        let items: Vec<Value> = menus.as_array().unwrap().iter().flat_map(|m| m["items"].as_array().unwrap().clone()).collect();
        items.iter().find(|i| i["command"] == id).expect("the row")["shortcut"].clone()
    }

    /// An override moves the key, the menu row and the control channel's keys at once, and resetting brings the built-in
    /// one back.
    #[test]
    fn an_override_reaches_the_keys_and_the_menu() {
        let mut t = TestApp::new();
        assert_eq!(menu_shortcut(&mut t, "view.newTab"), "Cmd+T");
        let tabs = t.app.view.tabs().tabs().len();
        let reply =
            t.ok("engine.execute", json!({"command": "settings.setShortcut", "params": {"command": "view.newTab", "shortcut": "Cmd+Alt+Shift+E"}}));
        assert_eq!(reply["set"], true, "{reply}");
        t.frame();
        assert_eq!(menu_shortcut(&mut t, "view.newTab"), "Cmd+Alt+Shift+E");
        press(&mut t, Key::T, Modifiers::COMMAND);
        assert_eq!(t.app.view.tabs().tabs().len(), tabs, "the built-in key no longer runs it");
        press(&mut t, Key::E, Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT);
        assert_eq!(t.app.view.tabs().tabs().len(), tabs + 1, "the new key does");
        let reply = t.ok("ui.key", json!({"key": "E", "cmd": true, "alt": true, "shift": true}));
        assert_eq!(reply["command"], "view.newTab");
        t.ok("engine.execute", json!({"command": "settings.resetShortcut", "params": {"command": "view.newTab"}}));
        t.frame();
        assert_eq!(menu_shortcut(&mut t, "view.newTab"), "Cmd+T");

        // The tools' letters and the numbered keys are listed, and stay where they are.
        let list = t.ok("engine.execute", json!({"command": "settings.listShortcuts", "params": {}}));
        let rows = list["shortcuts"].as_array().unwrap();
        let draw = rows.iter().find(|r| r["command"] == "tool.draw").expect("the Draw tool");
        assert_eq!((&draw["fixed"], &draw["shortcut"]), (&json!(true), &json!("P")));
        let reply = t.ok(
            "engine.execute",
            json!({"command": "settings.setShortcut", "params": {"command": "view.newTab", "shortcut": "Cmd+1", "replace": true}}),
        );
        assert!(reply["set"] == false && reply["conflicts"][0]["fixed"] == true, "{reply}");
    }

    /// A macro's shortcut runs it on the selection from the keyboard, over a key the canvas takes and from the control
    /// channel; `replace` takes the combination from the command that had it, and the macro's menu row shows it.
    #[test]
    fn a_macros_shortcut_runs_the_macro() {
        let mut t = TestApp::new();
        let steps = json!([{"command": "glyph.newGlyph", "params": {"name": "A.alt"}}]);
        let file = json!({"format": "glyphcraft.macro", "version": 1, "title": "Alternate", "description": "", "steps": steps});
        let files = vec![("Alternate.fcmacro".to_string(), Ok(file.to_string().into_bytes()))];
        t.app.session.extensions_mut().sync_macros(files, Default::default());
        t.frame();
        let assign = |t: &mut TestApp, shortcut: &str| {
            let params = json!({"command": "script.run", "params": {"macro": "Alternate.fcmacro"}, "shortcut": shortcut, "replace": true});
            let reply = t.ok("engine.execute", json!({"command": "settings.setShortcut", "params": params}));
            assert_eq!(reply["set"], true, "{reply}");
            t.frame();
            assert_eq!(menu_shortcut(t, "script.run"), shortcut);
        };
        // Whether the macro made its glyph, which is then undone.
        let ran = |t: &mut TestApp| {
            let made = t.app.session.font().unwrap().glyph("A.alt").is_some();
            if made {
                t.ok("engine.execute", json!({"command": "edit.undo"}));
                assert!(t.app.session.font().unwrap().glyph("A.alt").is_none());
            }
            made
        };

        let tabs = t.app.view.tabs().tabs().len();
        assign(&mut t, "Cmd+T");
        press(&mut t, Key::T, Modifiers::COMMAND);
        assert!(ran(&mut t), "{}", t.app.status);
        assert_eq!(t.app.view.tabs().tabs().len(), tabs, "the key was taken from View › New Tab");
        let reply = t.ok("ui.key", json!({"key": "T", "cmd": true}));
        assert_eq!((&reply["handled"], &reply["command"]), (&json!(true), &json!("script.run")), "{reply}");
        assert!(ran(&mut t), "{reply}");

        // The canvas takes the arrows before any menu shortcut, in edit mode and in text mode.
        assign(&mut t, "Cmd+Alt+Shift+Left");
        for tool in ["select", crate::canvas::text::TEXT_TOOL] {
            t.ok("ui.tool.select", json!({"tool": tool}));
            let mods = glyphcraft_tools::Modifiers { shift: true, alt: true, cmd: true, ctrl: false };
            let key = glyphcraft_tools::KeyEvent::press(glyphcraft_tools::Key::Left, mods);
            t.app.sent.push(crate::app::Msg::Tool(crate::canvas::tools::ToolInput::Key(key)));
            t.frame();
            assert!(ran(&mut t), "{tool}: {}", t.app.status);
        }

        t.ok("engine.execute", json!({"command": "settings.resetShortcut", "params": {}}));
        t.frame();
        press(&mut t, Key::T, Modifiers::COMMAND);
        assert_eq!(t.app.view.tabs().tabs().len(), tabs + 1, "the built-in key is back");
        assert!(!ran(&mut t));
    }

    /// A macro whose path makes a longer key than the keymap takes still gets a definition, and a script module goes
    /// by its id.
    #[test]
    fn every_macro_and_module_shortcut_has_a_definition() {
        let long = format!("{}/{}.fcmacro", "a".repeat(200), "b".repeat(200));
        let stored = json!([
            {"command": "script.run", "params": {"macro": long}, "shortcut": "Cmd+Alt+Shift+F9"},
            {"command": "plugin.runFilter", "params": {"id": "org.test.flt"}, "shortcut": "Cmd+Alt+Shift+F10"},
            {"command": "script.run", "params": {"module": "org.test.script"}, "shortcut": "Cmd+Alt+Shift+F11"},
            {"command": "edit.undo", "shortcut": "Cmd+Alt+U"},
        ]);
        let keys = super::module_keys(&super::Custom::read(&stored));
        assert_eq!(keys.len(), 3);
        for key in &keys {
            let def = key.definition().expect("a definition");
            assert!(def.command.key().len() <= super::MAX_KEY && key.is(&def.command.id), "{}", def.command.id);
        }
        assert!(keys.iter().any(|key| key.command.params == json!({"macro": long})));
        let script = keys.iter().find(|key| key.command.params == json!({"module": "org.test.script"})).expect("the script module's");
        assert_eq!(script.label, "org.test.script");
    }

    /// A shortcut whose macro is no macro of the Macros folder runs nothing, also when a file has that name.
    #[test]
    fn a_shortcut_runs_no_macro_file_from_elsewhere() {
        use craft::ui::runtime::commands::CommandRef;
        let file = std::env::temp_dir().join(format!("glyphcraft-ui-shortcut-{}.fcmacro", std::process::id()));
        let steps = json!([{"command": "glyph.newGlyph", "params": {"name": "elsewhere"}}]);
        let program = json!({"format": "glyphcraft.macro", "version": 1, "title": "Elsewhere", "description": "", "steps": steps});
        std::fs::write(&file, program.to_string()).unwrap();
        let mut t = TestApp::new();
        let errors = super::run_module(&mut t.app, CommandRef::with_params("script.run", json!({"macro": file})));
        assert!(errors.iter().any(|e| e.contains("Macros folder")), "{errors:?}");
        t.app.session.execute("script.run", &json!({"macro": file})).unwrap();
        let _ = std::fs::remove_file(&file);
    }

    /// With nothing focused, an arrow with modifiers is the canvas's: in edit mode it moves the selected node and leaves
    /// the sidebearings alone, in text mode it kerns the pair at the cursor.
    #[test]
    fn arrows_with_modifiers_reach_the_canvas_with_nothing_focused() {
        use craft::ui::runtime::commands::CommandRef;
        use glyphcraft_engine::model::Shape;

        let mut session = glyphcraft_engine::Session::with_document();
        for glyph in ["A", "V"] {
            session.execute("glyph.newGlyph", &json!({"name": glyph})).ok();
        }
        session.execute("path.addRectangle", &json!({"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200})).unwrap();
        let mut t = TestApp::with(session);
        t.app.sent.push(crate::app::Msg::View(crate::app::ViewMsg::SelectGlyph("A".into())));
        t.frames(2);
        t.app.fire(CommandRef::with_params("selection.set", json!({"points": [[0, 2]]})));
        t.frames(2);
        let read = |t: &TestApp| {
            let layer = &t.app.session.font().unwrap().glyph("A").unwrap().layers[0];
            let Shape::Path(path) = &layer.shapes[0] else { panic!("the rectangle") };
            (layer.width, path.nodes[0].point().x, path.nodes[2].point().x)
        };
        let (width, still, moved) = read(&t);
        press(&mut t, Key::ArrowRight, Modifiers::COMMAND);
        t.frame();
        assert_eq!(read(&t), (width, still, moved + 100.0), "{}", t.app.status);
        assert!(!crate::app::catalog::shortcut_works("spacing.increaseRightSidebearing", false, "select"));

        t.app.fire(CommandRef::with_params("editView.setText", json!({"glyphs": ["A", "V"]})));
        t.app.fire(CommandRef::with_params("editView.toggleTextMode", json!({"mode": "text"})));
        t.app.fire(CommandRef::with_params("editView.setCursor", json!({"index": 1})));
        t.frames(2);
        let before = t.app.session.active().unwrap().revision;
        // Control and Alt: the command key off the Mac.
        press(&mut t, Key::ArrowLeft, if cfg!(target_os = "macos") { Modifiers::CTRL } else { Modifiers::COMMAND } | Modifiers::ALT);
        t.frame();
        assert_ne!(t.app.session.active().unwrap().revision, before, "{}", t.app.status);
    }

    #[test]
    fn a_corrupt_stored_shortcut_is_dropped_with_a_notice() {
        let mut t = TestApp::new();
        t.app
            .session
            .settings_mut()
            .set_reserved(Reserved::Shortcuts, &json!([{"command": "view.newTab", "shortcut": "Nope+9"}, {"command": "edit.undo", "shortcut": ""}]))
            .unwrap();
        t.frame();
        assert!(t.app.status.contains("view.newTab"), "{}", t.app.status);
        assert_eq!(menu_shortcut(&mut t, "view.newTab"), "Cmd+T");
        assert_eq!(menu_shortcut(&mut t, "edit.undo"), "");
    }
}
