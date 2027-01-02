//! The languages of the interface (docs/decisions/0011-interface-languages.md), without a UI toolkit: [`tongue`] holds
//! the catalogs and finds the translation of an English text, [`plain_text`] writes a message of the engine for a person.

mod english;
pub mod plain_text;
pub mod tongue;

/// A font whose second master has a name that is a word of the app too.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
fn font_with_bold() -> glyphcraft_engine::Session {
    let mut session = glyphcraft_engine::Session::with_document();
    let box_of_n = serde_json::json!({"glyph": "n", "x": 50, "y": 0, "width": 400, "height": 500});
    session.execute("path.addRectangle", &box_of_n).expect("a glyph");
    session
        .edit("a second weight", |font| {
            let mut bold = font.default_master()?.clone();
            bold.id = "m02".into();
            bold.name = "Bold".into();
            std::sync::Arc::make_mut(&mut font.masters).push(bold);
            Ok(())
        })
        .expect("a master");
    session
}
