use super::*;

/// On a disk that takes `A.glif` and `a.glif` for the same file, a glyph renamed from `A` to `a` was removed right after it
/// was saved.
#[test]
fn a_file_under_another_spelling_of_its_name_is_not_removed() {
    let stale = ["glyphs/A.glif".to_string(), "glyphs/b.glif".to_string()];
    let files = || ["glyphs/a.glif", "glyphs/c.glif"].into_iter();
    assert_eq!(not_among(&stale, files(), |path| Some(path.to_lowercase())), ["glyphs/b.glif"]);
    assert_eq!(not_among(&stale, files(), |path| Some(path.to_string())), ["glyphs/A.glif", "glyphs/b.glif"]);
}

/// A font from somebody else can have links in it.
#[cfg(unix)]
#[test]
fn a_save_writes_nothing_through_a_link_that_leads_out_of_the_font() {
    use std::os::unix::fs::symlink;
    let base = std::env::temp_dir().join(format!("glyphcraft-save-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let files: UfoFiles = ["glyphs/a.glif", "glyphs/contents.plist", "metainfo.plist"].map(|name| (name.to_string(), b"new".to_vec())).into();
    std::fs::create_dir_all(base.join("outside")).unwrap();
    std::fs::write(base.join("outside/a.glif"), "mine").unwrap();
    let font = |name: &str| {
        let ufo = base.join(name);
        std::fs::create_dir_all(&ufo).unwrap();
        std::fs::write(ufo.join("metainfo.plist"), "old").unwrap();
        ufo
    };
    let (folder, file, nowhere, within) = (font("folder.ufo"), font("file.ufo"), font("nowhere.ufo"), font("within.ufo"));
    symlink(base.join("outside"), folder.join("glyphs")).unwrap();
    for (ufo, to) in [(&file, base.join("outside/a.glif")), (&nowhere, base.join("outside/b.glif")), (&within, within.join("real.glif"))] {
        std::fs::create_dir_all(ufo.join("glyphs")).unwrap();
        symlink(to, ufo.join("glyphs/a.glif")).unwrap();
    }
    std::fs::write(within.join("real.glif"), "old").unwrap();
    for ufo in [&folder, &file, &nowhere] {
        let refused = crate::io::write_ufo(ufo, &files).unwrap_err().to_string();
        assert!(refused.contains("link"), "{refused}");
        assert_eq!(std::fs::read(ufo.join("metainfo.plist")).unwrap(), b"old", "nothing else is written either");
    }
    assert_eq!(std::fs::read_dir(base.join("outside")).unwrap().count(), 1);
    assert_eq!(std::fs::read(base.join("outside/a.glif")).unwrap(), b"mine");
    crate::io::write_ufo(&within, &files).unwrap();
    assert_eq!(std::fs::read(within.join("real.glif")).unwrap(), b"new");
    std::fs::remove_dir_all(&base).unwrap();
}
