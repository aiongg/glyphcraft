//! A drawing on the clipboard, in one text for both sides: other apps read an SVG document, and GlyphCraft finds its own
//! copy, with anchors, components and hints, inside it.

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

/// Whether the text is a drawing and no words.
pub fn is_drawing(text: &str) -> bool {
    text.trim_start().starts_with("<svg")
}

#[cfg(test)]
mod tests {
    use super::{both, own};

    #[test]
    fn own_copy_is_found_in_the_drawing() {
        let json = r#"{"name":"a ]]> b"}"#;
        let text = both(json, "<svg viewBox=\"0 0 1 1\"><path d=\"M0 0\"/></svg>");
        assert!(text.starts_with("<svg") && text.matches("]]>").count() == 1);
        assert_eq!(serde_json::from_str::<serde_json::Value>(own(&text)).unwrap(), serde_json::from_str::<serde_json::Value>(json).unwrap());
        assert_eq!(own("<svg></svg>"), "<svg></svg>");
    }
}
