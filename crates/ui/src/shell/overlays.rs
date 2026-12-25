//! The Annotation tool's shell commands: Select All for annotations and the annotation sub-tools. The drawing is
//! `canvas::overlays`; the switches of the display aids are the engine's (`super::switches`).

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_tools::Selection;
use glyphcraft_tools::annotate::{SUB_TOOLS, sub_tool_id};
use serde_json::Value;

use super::commands::{Module, UiCommand};
use crate::app::GlyphCraftApp;

pub const MODULE: Module = Module { commands: COMMANDS, run };

const fn command(id: &'static str, label: &'static str, menu: &'static [&'static str], params: &'static str) -> UiCommand {
    UiCommand { id, label, menu, shortcut: None, params }
}

const COMMANDS: &[UiCommand] = &[
    command(
        "annotation.selectAll",
        "Select All Annotations",
        &[],
        "{glyph?: name (the edited glyph), layer?: id} select every annotation of the edited layer and nothing else; the Annotation tool runs it for Cmd+A",
    ),
    command(
        "annotation.setTool",
        "Choose Annotation Sub-tool",
        &[],
        "{tool: \"select\" | \"text\" | \"arrow\" | \"circle\" | \"plus\" | \"minus\"} make that annotation sub-tool the active tool; a gesture in progress is cancelled",
    ),
];

/// The parameters of one command, with errors that name it.
struct Args<'a> {
    id: &'a str,
    params: &'a Value,
}

impl Args<'_> {
    fn err(&self, message: impl std::fmt::Display) -> String {
        format!("{}: {message}", self.id)
    }

    fn string(&self, key: &str) -> Result<Option<&str>, String> {
        match self.params.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(self.err(format!("`{key}` must be a string"))),
        }
    }
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let args = Args { id: &command.id, params: &command.params };
    match command.id.as_str() {
        "annotation.setTool" => {
            let names: Vec<&str> = SUB_TOOLS.iter().map(|(n, _, _)| *n).collect();
            let name = args.string("tool")?.ok_or_else(|| args.err(format!("`tool` is required: one of {}", names.join(", "))))?;
            let tool = sub_tool_id(name).ok_or_else(|| args.err(format!("unknown sub-tool `{name}`; the sub-tools are {}", names.join(", "))))?;
            app.view.tool = tool;
            crate::canvas::tools::apply::select_tool(app, tool)
        }
        "annotation.selectAll" => {
            crate::canvas::tools::apply::sync(app);
            let target = crate::canvas::tools::target(&app.session, &app.view)
                .filter(|_| !app.font_view_shows())
                .ok_or_else(|| args.err("no glyph is being edited"))?;
            if let Some(glyph) = args.string("glyph")?
                && glyph != target.glyph
            {
                return Err(args.err(format!("`{glyph}` is not the glyph being edited (`{}`); open it first", target.glyph)));
            }
            if let Some(layer) = args.string("layer")?
                && layer != target.layer
            {
                return Err(args.err(format!("layer `{layer}` is not the layer being edited (`{}`)", target.layer)));
            }
            let font = app.session.font().map_err(|e| e.to_string())?;
            let layer = target.layer_in(font).ok_or_else(|| args.err("the edited layer is missing"))?;
            let mut selection = Selection::new();
            if app.view.display.annotations {
                selection.annotations.extend(0..layer.parts(target.side).annotations.len());
            }
            app.tools.selection = selection;
            Ok(())
        }
        other => Err(format!("no overlay command `{other}`")),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod live_audit_tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::menu::Node;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use crate::app::{APP, GlyphCraftApp, Msg};

    /// View › Audit › Live Audit fires `audit.toggleLiveAudit`, which switches live audit on and off.
    #[test]
    fn the_view_menu_has_the_live_audit_switch() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let view = app.catalog.menu.menus.iter().find(|m| m.title == "View").expect("the View menu");
        let audit = view
            .children
            .iter()
            .find_map(|n| match n {
                Node::Submenu { label, children, .. } if label == "Audit" => Some(children),
                _ => None,
            })
            .expect("the Audit submenu");
        let row = audit
            .iter()
            .find_map(|n| match n {
                Node::Item(item) if item.command.id == "audit.toggleLiveAudit" => Some(item.label.clone()),
                _ => None,
            })
            .expect("the Live Audit row");
        assert_eq!(row, "Live Audit");

        app.fire(CommandRef::new("audit.toggleLiveAudit"));
        app.drain();
        assert!(app.overlays.switches.live_audit, "the row toggles live audit on");
        app.sent.push(Msg::Shell(CommandRef::with_params("audit.toggleLiveAudit", json!({"on": false}))));
        app.drain();
        assert!(!app.overlays.switches.live_audit);
    }
}
