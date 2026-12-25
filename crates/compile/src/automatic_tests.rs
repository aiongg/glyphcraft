// Tests may index and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::Snippet;

use super::*;

/// A new font with these glyphs too and an automatic `liga`.
fn font(glyphs: &[&str]) -> Font {
    let mut f = Font::new("Kept");
    for name in glyphs {
        // A new font holds the basic letters.
        if f.glyphs.get(name).is_none() {
            f.glyphs.push(Glyph::new(*name));
        }
    }
    let liga = Snippet { name: "liga".into(), automatic: true, ..Snippet::default() };
    Arc::make_mut(&mut f.features).features = vec![liga];
    f
}

fn data() -> Arc<GlyphData> {
    Arc::new(GlyphData::new().unwrap())
}

/// A build of an earlier revision that ends after one of a later revision leaves the later one's code.
#[test]
fn the_code_of_a_later_revision_stays_when_an_earlier_build_ends_after_it() {
    let (data, store) = (data(), AutomaticCode::default());
    let (before, now) = (font(&["f", "i"]), font(&["f", "i", "f_i"]));
    store.of_document(1, 6).written(&now, &data, None);
    store.of_document(1, 5).written(&before, &data, None);
    assert!(store.of_document(1, 6).known(&now, &data, None).is_some());
    // One of another document is no earlier state of this one.
    store.of_document(2, 1).written(&before, &data, None);
    assert!(store.of_document(2, 1).known(&before, &data, None).is_some());
    store.of_document(1, 7).written(&before, &data, None);
    assert!(store.of_document(1, 7).known(&before, &data, None).is_some());
    assert!(store.of_document(1, 7).known(&now, &data, None).is_none(), "one result for the same glyphs");
}

/// Masters whose builds hold different glyphs keep their code side by side, and beside the exporting glyphs' one; lists the
/// font moved on from go.
#[test]
fn each_list_of_glyphs_keeps_its_code() {
    let (data, store) = (data(), AutomaticCode::default());
    let f = font(&["a", "f", "i", "l", "f_i", "f_l", "o"]);
    let list = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let (first, second) = (list(&["f", "i", "f_i"]), list(&["f", "l", "f_l"]));
    let code = store.of_document(1, 1);
    code.written(&f, &data, None);
    code.written(&f, &data, Some(&first));
    code.written(&f, &data, Some(&second));
    let known = |names: Option<&[String]>| code.known(&f, &data, names).is_some();
    assert!(known(None) && known(Some(&first)) && known(Some(&second)));
    for (revision, name) in (2..).zip(["a", "f", "i", "l", "o"]) {
        store.of_document(1, revision).written(&f, &data, Some(&list(&[name])));
    }
    assert!(known(None) && !known(Some(&first)) && !known(Some(&second)));
    assert_eq!(store.store.lock().unwrap().stored.len(), 1 + MAX_LISTS);
}

/// A build that ends after its document was closed holds on to nothing.
#[test]
fn nothing_is_kept_of_a_closed_document() {
    let (data, store) = (data(), AutomaticCode::default());
    let f = font(&["f", "i", "f_i"]);
    let code = store.of_document(1, 1);
    code.written(&f, &data, None);
    store.close(1);
    assert!(code.known(&f, &data, None).is_none());
    let _ = code.written(&f, &data, None);
    let _ = code.aside().written(&f, &data, None);
    assert!(code.known(&f, &data, None).is_none());
}
