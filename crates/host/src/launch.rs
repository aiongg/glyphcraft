//! What a front end opens as it starts (the Start Window rule).
//!
//! A file opens with `file.open`; a `glyphcraft://show/` URL opens its files with `url.open`, whose reply names the
//! glyphs to show for each. With neither, a new font opens when `start.showAtLaunch` is off. The Start Window shows
//! whenever no document is open after that.

use glyphcraft_engine::Session;
use serde_json::{Value, json};

/// The setting that shows the Start Window when nothing is opened (on by default).
pub const SHOW_AT_LAUNCH: &str = "start.showAtLaunch";
/// The URL scheme, with its colon.
const SCHEME: &str = "glyphcraft:";

/// What a command line or the system asks the app to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    /// A font file.
    File(String),
    /// A `glyphcraft://show/?…` URL.
    Url(String),
}

impl Launch {
    /// `argument` as a URL when it starts with the scheme in any case, else as a file.
    pub fn of(argument: &str) -> Launch {
        match argument.get(..SCHEME.len()) {
            Some(start) if start.eq_ignore_ascii_case(SCHEME) => Launch::Url(argument.to_string()),
            _ => Launch::File(argument.to_string()),
        }
    }
}

/// What [`launch`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launched {
    /// The reply of `file.open`, `url.open` or `file.new`; `None` when nothing was run or it failed.
    pub reply: Option<Value>,
    /// Why the file or URL did not open.
    pub problem: Option<String>,
    /// No document is open: the front end shows its Start Window.
    pub start_window: bool,
}

/// Opens what the front end starts with, once the settings are read.
pub fn launch(session: &mut Session, argument: Option<&Launch>) -> Launched {
    let run = match argument {
        Some(Launch::File(path)) => Some(("file.open", json!({ "path": path }))),
        Some(Launch::Url(url)) => Some(("url.open", json!({ "url": url }))),
        None if session.settings().get_bool(SHOW_AT_LAUNCH).unwrap_or(true) => None,
        None => Some(("file.new", json!({}))),
    };
    let mut out = Launched::default();
    if let Some((command, params)) = run {
        match session.execute(command, &params) {
            Ok(reply) => out.reply = Some(reply),
            Err(e) => out.problem = Some(format!("{command}: {e}")),
        }
    }
    out.start_window = session.documents().is_empty();
    out
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_argument_is_a_url_by_its_scheme_and_a_file_otherwise() {
        let url = "GlyphCraft://show/?path=/fonts/a.glyphs";
        assert_eq!(Launch::of(url), Launch::Url(url.into()));
        assert_eq!(Launch::of("fonts/glyphcraft.glyphs"), Launch::File("fonts/glyphcraft.glyphs".into()));
        assert_eq!(Launch::of("é"), Launch::File("é".into()));
    }

    #[test]
    fn the_start_window_shows_whenever_nothing_is_open_after_the_launch() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-host-launch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("launch.glyphcraft").to_string_lossy().into_owned();
        Session::with_document().execute("file.saveAs", &json!({ "path": path })).unwrap();

        let mut s = Session::new();
        let opened = launch(&mut s, Some(&Launch::File(path)));
        assert!(opened.reply.is_some() && opened.problem.is_none() && !opened.start_window, "{opened:?}");
        assert_eq!(s.documents().len(), 1);

        let missing = launch(&mut Session::new(), Some(&Launch::File(dir.join("missing.glyphcraft").to_string_lossy().into_owned())));
        assert!(missing.start_window && missing.problem.unwrap().starts_with("file.open: "));
        let bad = launch(&mut Session::new(), Some(&Launch::Url("glyphcraft://nothing/".into())));
        assert!(bad.start_window && bad.problem.unwrap().starts_with("url.open: "));

        assert_eq!(launch(&mut Session::new(), None), Launched { start_window: true, ..Launched::default() });
        let mut s = Session::new();
        s.execute("settings.set", &json!({ "id": SHOW_AT_LAUNCH, "value": false })).unwrap();
        assert!(!launch(&mut s, None).start_window);
        assert_eq!(s.documents().len(), 1, "a new font");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
