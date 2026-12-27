//! `fontView.glyphMenu`: Font View's glyph menu as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Glyph, GlyphTable, MAX_GLYPH_TAGS};
use serde_json::{Value, json};

/// `Aa` (exported) and `Bb` (not exported); the font uses `tags` tags, `t0000` upwards. A glyph
/// holds at most `MAX_GLYPH_TAGS`, so `Aa` takes the first ones and the rest go to extra glyphs.
fn session(tags: usize) -> Session {
    let mut f = Font::new("Menu");
    let names: Vec<String> = (0..tags).map(|i| format!("t{i:04}")).collect();
    let mut chunks = names.chunks(MAX_GLYPH_TAGS);
    let mut a = Glyph::new("Aa");
    a.info.tags = chunks.next().unwrap_or_default().to_vec();
    let mut b = Glyph::new("Bb");
    b.export = false;
    let mut glyphs = vec![Arc::new(a), Arc::new(b)];
    for (i, chunk) in chunks.enumerate() {
        let mut g = Glyph::new(format!("tagged{i}"));
        g.info.tags = chunk.to_vec();
        glyphs.push(Arc::new(g));
    }
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn menu(s: &mut Session, glyphs: &[&str]) -> Value {
    s.query("fontView.glyphMenu", &json!({"glyphs": glyphs})).unwrap()
}
