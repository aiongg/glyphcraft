// Included with `include!` by the corpus tests that walk the whole of `corpus/`, and by the
// test of the pins (`corpus.rs`).

/// Folders of `corpus/` that the tests that read every font or source there leave out: other
/// projects' test suites, because many of their files are damaged or edited by hand on purpose, and
/// `newsreader`, whose 18 masters are there for the shape check of path operations and one named test. The tests
/// of a behaviour name the files they use.
const SUITES: [&str; 7] = ["afdko", "booleanoperations", "fontmake", "glyphslib", "newsreader", "skia-pathops", "ufo2ft"]; // brand-ok: folder names

fn is_suite(folder: impl AsRef<std::ffi::OsStr>) -> bool {
    SUITES.iter().any(|s| folder.as_ref() == *s)
}
