//! What the panel Kerning and the dialogs about kerning share: how a side of a pair looks, the names of groups, pasted pairs,
//! and which pairs are selected.

use egui::{Context, Id, Rect, Ui, ViewportId};
use glyphcraft_kit::controls::words;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::cmd::flavour_of;
use glyphcraft_kit::state::{KernPairs, Question};
use glyphcraft_kit::{Cx, Look, Value, json, own, plain};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position, facing, group_exists};

/// The dialogs that ask before two groups become one, and before pasted pairs replace others.
const MERGE: &str = "23.3.7";
const THERE: &str = "23.3.8";
/// The most names a message gives.
const NAMED: usize = 8;

/// One side of a pair: a letter's name, or `@group` in the color of groups.
pub fn side(ui: &Ui, cell: Rect, side: &str) {
    let look = Look::of(ui);
    words(ui, cell, own(side), if side.starts_with('@') { look.hold } else { look.text });
}

/// The letter a side is shown with: of a group the one named like it, else the first.
pub fn letter(index: &KernIndex, direction: Direction, position: Position, side: &str) -> Option<String> {
    let Some(group) = side.strip_prefix('@') else { return Some(side.to_owned()) };
    let facing = facing(direction, position);
    index.members(facing, group).find(|name| *name == group).or_else(|| index.members(facing, group).next()).map(str::to_owned)
}

fn seen() -> Id {
    Id::unique("the pairs of the panel Kerning are seen")
}

/// Says that the list of pairs is drawn in this frame.
pub fn mark_seen(ctx: &Context) {
    let window = ctx.viewport_id();
    let frame = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(seen(), (window, frame)));
}

/// The pairs selected in the panel Kerning, while the panel shows them.
pub fn selected<'a>(ctx: &Context, cx: &Cx<'a>) -> Option<&'a KernPairs> {
    let (window, frame) = ctx.data(|data| data.get_temp::<(ViewportId, u64)>(seen()))?;
    // A dialog can be drawn before the panel is in the same frame.
    let drawn = frame.saturating_add(1) >= ctx.cumulative_pass_nr_for(window);
    let pairs = &cx.stand.pairs;
    (drawn && !pairs.sides.is_empty() && cx.doc()?.id == pairs.font).then_some(pairs)
}

/// Opens the window Kerning Groups at a side of the letters, `left` or `right`, with a group in view.
pub fn open_groups(cx: &Cx<'_>, side: &'static str, group: Option<String>) {
    cx.desk(move |_, stand| stand.groups_at = Some((side, group)));
    cx.open("22.2.14");
}

/// Gives a group another name everywhere, or asks whether to merge the two where another group has it. `first` is the side
/// of the pair that is read first.
pub fn rename_group(cx: &Cx<'_>, direction: &str, first: bool, from: &str, to: &str) {
    let (Some(font), Some(way)) = (cx.font(), Direction::from_name(direction)) else { return };
    let side = facing(way, if first { Position::First } else { Position::Second });
    if group_exists(font, side, to) {
        let params = json!({ "side": side.name(), "into": to, "from": from });
        cx.desk(move |_, stand| stand.question = Some(Question { command: "kerning.joinGroups", params, names: Vec::new() }));
        cx.open(MERGE);
        return;
    }
    let column = if first { "left" } else { "right" };
    cx.run("kerning.renameGroup", json!({ "side": column, "from": from, "to": to, "scope": "font", "direction": direction }));
}

/// Adds the pairs of the clipboard to a master, or asks first where it has some of them with other values.
pub fn paste(cx: &Cx<'_>, master: &str, text: String) {
    let params = json!({ "text": text, "master": master });
    cx.work_then(
        move |session, _, stand| {
            let mut asked = params.clone();
            if let Some(asked) = asked.as_object_mut() {
                asked.insert("onConflict".to_owned(), json!("ask"));
            }
            match session.execute("kerning.pastePairs", &asked) {
                Ok(reply) if reply["asked"].as_bool() == Some(true) => {
                    stand.question = Some(Question { command: "kerning.pastePairs", params, names: Vec::new() });
                    None
                }
                Ok(reply) => Some(pasted(&reply)),
                // Another program's text is no list of pairs: the reader's line and byte would say nothing about it.
                Err(_) if params["text"].as_str().is_some_and(|text| flavour_of(text) != "kerningPairs") => {
                    Some("Paste: the clipboard holds no kerning pairs".to_owned())
                }
                Err(e) => Some(plain(&e)),
            }
        },
        |cx, said| match said {
            Some(said) => cx.say(said),
            None => cx.open(THERE),
        },
    );
}

/// Carries out a paste after the question; gives what is said then.
pub fn paste_with(session: &mut Session, params: &Value, answer: &str) -> String {
    let mut params = params.clone();
    if let Some(params) = params.as_object_mut() {
        params.insert("onConflict".to_owned(), json!(answer));
    }
    session.execute("kerning.pastePairs", &params).map_or_else(|e| plain(&e), |reply| pasted(&reply))
}

fn pasted(reply: &Value) -> String {
    let count = |key: &str| reply[key].as_u64().unwrap_or(0);
    let pairs = count("added").saturating_add(count("overwritten"));
    let mut said = if pairs == 1 { "Pasted 1 pair".to_owned() } else { format!("Pasted {pairs} pairs") };
    for (key, glyphs) in [("unknownGlyphs", true), ("unknownGroups", false)] {
        let names: Vec<&str> = reply[key].as_array().into_iter().flatten().filter_map(Value::as_str).take(NAMED).collect();
        if !names.is_empty() {
            let names = names.join(", ");
            let message = if glyphs { format!("Glyphs this font lacks: {names}") } else { format!("Groups this font lacks: {names}") };
            // A line of its own, so that it is found in the catalogs.
            said.push('\n');
            said.push_str(&message);
        }
    }
    said
}
