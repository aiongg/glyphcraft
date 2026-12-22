// Included with `include!` by the corpus tests that walk the whole of `corpus/`, and by the
// test of the pins (`corpus.rs`).

/// Folders of `corpus/` that hold another project's test suite. Many of their files are damaged
/// or edited by hand on purpose, so the tests that read every font or source under `corpus/`
/// leave them out; the tests of a behaviour name the files they use.
const SUITES: [&str; 6] = ["afdko", "booleanoperations", "fontmake", "glyphslib", "skia-pathops", "ufo2ft"]; // brand-ok: folder names

fn is_suite(folder: impl AsRef<std::ffi::OsStr>) -> bool {
    SUITES.iter().any(|s| folder.as_ref() == *s)
}
