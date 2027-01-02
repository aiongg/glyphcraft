//! A drawing on the clipboard, in one text for both sides: other apps read an SVG document, and GlyphCraft finds its own
//! copy, with anchors, components and hints, inside it.

use egui::{Context, Event, Id, Ui, ViewportId};

const START: &str = "<metadata><![CDATA[";
const END: &str = "]]></metadata></svg>";

/// `svg` with `own`, the engine's own text of the copy (JSON), inside.
pub fn both(own: &str, svg: &str) -> String {
    let Some(before) = svg.trim_end().strip_suffix("</svg>") else { return own.to_owned() };
    // The end of a CDATA part can only stand within a string of the JSON, where it can be written another way.
    format!("{before}{START}{}{END}", own.replace("]]>", "]]\\u003e"))
}

/// What the app reads of a text from the clipboard: its own copy if there is one inside, else the text.
pub fn own(text: &str) -> &str {
    let inside = || text.trim_start().starts_with("<svg").then(|| text.trim_end().strip_suffix(END)?.split_once(START)).flatten();
    inside().map_or(text, |(_, own)| own)
}

/// What a text from the clipboard is, when it isn't words that can be typed into a line. Every kind that a part of the app
/// copies for itself has a name of its own in the engine or is JSON, and JSON is never typed, so that what a part copies in
/// future is not either.
pub fn no_words(text: &str) -> Option<&'static str> {
    Some(match glyphcraft_engine::cmd::flavour_of(text) {
        "text" => return None,
        // Words can begin with a bracket, too.
        "glyphsDict" if !(text.contains(" = ") && text.contains(';')) => return None,
        "glyphs" => "These are glyphs, not text. Paste them in Glyphs",
        "kerningPairs" => "These are kerning pairs, not text. Paste them in the panel Kerning",
        "kerningGroup" => "This is a kerning group, not text. Paste it on glyphs",
        "pdf" => "This is a drawing, not text. Paste it with a drawing tool",
        "featureEntries" => "These are features, not text. Paste them in Font Info",
        "infoRows" => "These are rows of Font Info, not text. Paste them there",
        "attributes" => "These are attributes, not text. Paste them with Select",
        "json" => "This is data, not text",
        _ => "This is a drawing, not text. Paste it with a drawing tool",
    })
}

/// Whether a text from the clipboard was copied by a part of the app, or is a drawing: no field shows it.
pub fn not_for_fields(text: &str) -> bool {
    no_words(text).is_some() && (!matches!(glyphcraft_engine::cmd::flavour_of(text), "json" | "svg") || text.contains("glyphcraft"))
}

/// What a part of a window takes from the clipboard wherever the keys are, also out of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Awaited {
    KerningPairs,
    /// Words in more than one line.
    Lines,
}

impl Awaited {
    const ALL: [Awaited; 2] = [Awaited::KerningPairs, Awaited::Lines];

    fn fits(self, text: &str) -> bool {
        match self {
            Awaited::KerningPairs => glyphcraft_engine::cmd::flavour_of(text) == "kerningPairs",
            Awaited::Lines => text.trim().lines().nth(1).is_some() && no_words(text).is_none(),
        }
    }

    fn wait(self, at: ViewportId) -> Id {
        Id::unique(("glyphcraft.paste-wait", self, at))
    }

    fn kept(self, at: ViewportId) -> Id {
        Id::unique(("glyphcraft.paste-kept", self, at))
    }
}

/// Says in each frame that a paste of this kind in this window is for the part that calls it.
pub fn await_paste(ui: &Ui, what: Awaited) {
    let ctx = ui.ctx();
    let (at, now) = (ctx.viewport_id(), ctx.cumulative_pass_nr());
    ctx.data_mut(|data| data.insert_temp(what.wait(at), now));
}

/// Takes the pastes that a part of the window `at` waits for out of its input, before a field gets them.
pub fn keep_awaited(ctx: &Context, at: ViewportId, events: &mut Vec<Event>) {
    let now = ctx.cumulative_pass_nr_for(at);
    for what in Awaited::ALL {
        if ctx.data(|data| data.get_temp::<u64>(what.wait(at))).is_none_or(|said| said.saturating_add(1) < now) {
            continue;
        }
        let taken = events.extract_if(.., |event| matches!(event, Event::Paste(text) if what.fits(text)));
        if let Some(Event::Paste(text)) = taken.last() {
            ctx.data_mut(|data| data.insert_temp(what.kept(at), (now, text)));
        }
    }
}

/// The paste that [`keep_awaited`] put by for this window, in this pass or the one before: one that nobody took then is no paste any more.
pub fn take_awaited(ui: &Ui, what: Awaited) -> Option<String> {
    let id = what.kept(ui.ctx().viewport_id());
    let now = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|data| data.remove_temp::<(u64, String)>(id)).filter(|(pass, _)| pass.saturating_add(1) >= now).map(|(_, text)| text)
}

#[cfg(test)]
mod tests {
    use super::{both, no_words, own};

    /// What a part of the app copied is never typed into a line, whoever copied it.
    #[test]
    fn only_words_are_typed() {
        let words = ["Hamburg", "{a}", "(n) o", "A\nV", "/a.alt/b"];
        assert_eq!(words.map(no_words), [None; 5]);
        let ours = [
            r#"{"glyphcraftSettings": 1, "rows": null}"#,
            "kerning-text\t1\nA\tV\t-40",
            "<svg viewBox=\"0 0 1 1\"><path d=\"M0 0\"/></svg>",
            &both(r#"{"format":"glyphcraft"}"#, "<svg viewBox=\"0 0 1 1\"></svg>"),
        ];
        assert!(ours.iter().all(|text| no_words(text).is_some()));
    }

    #[test]
    fn own_copy_is_found_in_the_drawing() {
        let json = r#"{"name":"a ]]> b"}"#;
        let text = both(json, "<svg viewBox=\"0 0 1 1\"><path d=\"M0 0\"/></svg>");
        assert!(text.starts_with("<svg") && text.matches("]]>").count() == 1);
        assert_eq!(serde_json::from_str::<serde_json::Value>(own(&text)).unwrap(), serde_json::from_str::<serde_json::Value>(json).unwrap());
        assert_eq!(own("<svg></svg>"), "<svg></svg>");
    }
}
