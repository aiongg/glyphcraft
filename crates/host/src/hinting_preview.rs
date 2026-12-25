//! The TrueType preview page (`hint.tt.showPreviewAddress`): a page that sets a text at every pixel size from
//! [`MIN_SIZE`] to [`MAX_SIZE`] in the hinted font, as the Hinting Preview does, and the font it loads.
//!
//! Rows: `hint.tt.showPreviewAddress`, `dialog.ttPreviewAddress`.
//!
//! [`build`] makes both from a session; a front end whose tab is not an engine text session composes the parts
//! ([`sample_text`], [`Export`], [`page`]) itself. A [`PreviewHost`] serves them: [`crate::server::PreviewServer`] on
//! the desktop, none in the browser. The page is plain HTML and CSS without a script: a browser that applies TrueType
//! hinting draws it with the font's instructions, which is what the page is for.

use std::fmt::Write as _;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Instance};
use glyphcraft_engine::text_session::{DEFAULT_TAB, SessionTextExt as _, check_tab};
use glyphcraft_textlayout::{Item, Text};
use serde_json::{Value, json};

use crate::{Scope, escape};

/// The file name the page loads its font from, beside the page.
pub const FONT_FILE: &str = "font.ttf";
/// The smallest and the largest pixel size on the page, as in the Hinting Preview.
pub const MIN_SIZE: u32 = 8;
pub const MAX_SIZE: u32 = 80;
/// Most characters of sample text on the page (each is set once per size).
pub const MAX_TEXT_CHARS: usize = 500;
/// The family name the page gives the served font in its `@font-face` rule.
const PAGE_FAMILY: &str = "GlyphCraft Hinting Preview";

/// What a preview server hands out: the page, and the font it loads from [`FONT_FILE`] beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Site {
    pub page: String,
    pub font: Vec<u8>,
}

/// A web server for the preview page.
pub trait PreviewHost: Send {
    /// Serves `site` to `scope` and returns the page's address. While a server runs for the same scope, it keeps its
    /// address and serves `site` from the next request on. For another scope a new server starts first and the old
    /// one stops after, so a failure leaves the running server as it was.
    fn serve(&mut self, site: Site, scope: Scope) -> Result<String, String>;
    /// Stops the server. Its port is closed when this returns.
    fn stop(&mut self);
}

/// What [`build`] shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// The sample text; `None`: the glyphs of `tab`, by their characters.
    pub text: Option<String>,
    /// A static instance by name, `#n` for an unnamed one; `None`: [`default_instance`].
    pub instance: Option<String>,
    /// The engine's text session the sample text is read from; `None`: the showing Edit View tab's, else the default tab.
    pub tab: Option<String>,
}

/// The page and font of a [`Request`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Built {
    pub site: Site,
    /// What the page shows, in one line for the person.
    pub summary: String,
    /// The warnings of the export.
    pub warnings: Vec<Value>,
}

/// Builds the page and the font of the active document. The font is what File › Export writes.
pub fn build(session: &mut Session, request: &Request) -> Result<Built, String> {
    let showing = session.showing_tab().map(|id| id.to_string());
    let tab = request.tab.as_deref().or(showing.as_deref()).unwrap_or(DEFAULT_TAB);
    check_tab(tab)?;
    let font = session.font().map_err(|e| e.to_string())?;
    let (text, left_out) = match &request.text {
        Some(given) => (given_text(given)?, 0),
        None => {
            let shown = session.text_session(tab).ok_or("no text is open to show: give `text`")?;
            sample_text(font, &shown.text)?
        }
    };
    let export = Export::new(font, request.instance.as_deref());
    let title = session.active().map(|d| d.title.clone()).unwrap_or_default();
    let reply = session.execute(Export::COMMAND, &export.params).map_err(|e| e.to_string())?;
    let built = export.read(&reply)?;
    Ok(Built {
        summary: summary(&built.instance, &text, left_out),
        site: Site { page: page(&title, &built.instance, &text), font: built.font },
        warnings: built.warnings,
    })
}

/// The text a person gave, with control characters as spaces.
pub fn given_text(given: &str) -> Result<String, String> {
    if given.chars().count() > MAX_TEXT_CHARS {
        return Err(format!("`text` may hold at most {MAX_TEXT_CHARS} characters"));
    }
    let text: String = given.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if text.trim().is_empty() {
        return Err("`text` holds no character to show".into());
    }
    Ok(text)
}

/// The glyphs of `shown` by their characters, and how many of them have none to show.
pub fn sample_text(font: &Font, shown: &Text) -> Result<(String, usize), String> {
    let encoded = |name: &str| font.glyph(name).and_then(|g| g.unicodes.first().copied()).and_then(char::from_u32).filter(|c| !c.is_control());
    let mut text = String::new();
    let mut left_out = 0usize;
    for item in shown.items().iter().take(MAX_TEXT_CHARS) {
        let c = match item {
            Item::Glyph { typed: Some(c), .. } if !c.is_control() => Some(*c),
            Item::Glyph { name, .. } => encoded(name),
            Item::Placeholder => shown.current_glyph().and_then(encoded),
            Item::Missing(_) => None,
            Item::LineBreak => Some(' '),
        };
        match c {
            Some(c) => text.push(c),
            None => left_out += 1,
        }
    }
    if text.trim().is_empty() {
        return Err("none of the edit view's glyphs has a character to show: give `text`".into());
    }
    Ok((text, left_out))
}

/// What the page shows, in one line for the person.
pub fn summary(instance: &str, text: &str, left_out: usize) -> String {
    let chars = text.chars().filter(|c| !c.is_whitespace()).count();
    let mut s = format!(
        "{instance}: {chars} {characters} at {MIN_SIZE} to {MAX_SIZE} pixels per em.",
        characters = glyphcraft_engine::model::noun(chars, "character", "characters")
    );
    if left_out > 0 {
        let _ = write!(
            s,
            " {left_out} {glyphs} left out.",
            glyphs = glyphcraft_engine::model::noun(left_out, "glyph without a character is", "glyphs without a character are")
        );
    }
    s
}

/// The first exported static instance, else the first static instance, labelled as the export names them; `None` when
/// the font has none, so the export builds its first master.
pub fn default_instance(font: &Font) -> Option<String> {
    let statics: Vec<(usize, &Instance)> = font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none()).collect();
    let (i, inst) = statics.iter().find(|(_, inst)| inst.exports).or_else(|| statics.first())?;
    Some(if inst.name.is_empty() { format!("#{i}") } else { inst.name.clone() })
}

/// The export the served font comes from: [`Export::COMMAND`] with `params`, whose reply [`Export::read`] takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub params: Value,
    label: Option<String>,
}

/// The font [`Export::read`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct Exported {
    pub font: Vec<u8>,
    pub instance: String,
    pub warnings: Vec<Value>,
}

impl Export {
    pub const COMMAND: &str = "file.exportStatic";

    /// `instance`, else the [`default_instance`] of `font`, with TrueType outlines and kept in memory.
    pub fn new(font: &Font, instance: Option<&str>) -> Export {
        let label = instance.map(str::to_string).or_else(|| default_instance(font));
        let mut params = json!({"outlines": "truetype", "containers": ["plain"]});
        if let (Some(label), Some(map)) = (&label, params.as_object_mut()) {
            map.insert("instances".into(), json!([label]));
        }
        Export { params, label }
    }

    /// The first font of the command's `reply`.
    pub fn read(self, reply: &Value) -> Result<Exported, String> {
        let first = reply.pointer("/fonts/0").ok_or("the export built no font")?;
        let data = first.pointer("/files/0/dataBase64").and_then(Value::as_str).ok_or("the export kept no font data")?;
        let font = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("the exported font cannot be read: {e}"))?;
        let list = |v: &Value| v.get("warnings").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut warnings = list(reply);
        warnings.extend(list(first));
        let instance = first.get("instance").and_then(Value::as_str).map(str::to_string).or(self.label).unwrap_or_default();
        Ok(Exported { font, instance, warnings })
    }
}

/// The preview page: `text` set in the served font once per pixel size, each line labelled with its size. CSS pixels
/// equal device pixels only at 100% zoom and display scaling, which the page says.
pub fn page(document: &str, instance: &str, text: &str) -> String {
    let title = escape(&format!("{document} {instance}").replace(char::is_control, " "));
    let sample = escape(text);
    let mut rows = String::new();
    for size in MIN_SIZE..=MAX_SIZE {
        let _ = writeln!(
            rows,
            "<div class=\"row\"><span class=\"size\">{size}</span><span class=\"sample\" style=\"font-size:{size}px\">{sample}</span></div>"
        );
    }
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}: hinting preview</title>\n<style>\n@font-face {{ font-family: \"{PAGE_FAMILY}\"; src: url(\"{FONT_FILE}\") format(\"truetype\"); }}\nbody {{ margin: 16px; background: #fff; color: #000; font: 13px sans-serif; }}\n.row {{ display: flex; align-items: baseline; white-space: nowrap; overflow: hidden; }}\n.size {{ flex: none; width: 2.5em; margin-right: 12px; text-align: right; color: #666; }}\n.sample {{ font-family: \"{PAGE_FAMILY}\"; line-height: 1.25; }}\n.note {{ color: #666; margin-bottom: 16px; }}\n</style>\n</head>\n<body>\n<h1 style=\"font-size: 15px\">{title}</h1>\n<p class=\"note\">Each line is set at the pixel size on its left, in pixels per em. Sizes are exact at 100% browser zoom and 100% display scaling. Reload the page after updating the preview in GlyphCraft.</p>\n{rows}</body>\n</html>\n"
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn session() -> Session {
        let mut s = Session::with_document();
        s.execute("path.addRectangle", &json!({"glyph": "A", "x": 0, "y": 0, "width": 400, "height": 600})).unwrap();
        s.execute("editView.setText", &json!({"text": "AB"})).unwrap();
        s
    }

    #[test]
    fn the_page_sets_the_tab_or_the_given_text_and_the_font_is_truetype() {
        let mut s = session();
        s.execute("glyph.newGlyph", &json!({"name": "A.alt"})).unwrap();
        s.execute("editView.setText", &json!({"text": "A/A.alt B"})).unwrap();
        let built = build(&mut s, &Request::default()).unwrap();
        assert_eq!(built.site.font.get(..4), Some(&[0u8, 1, 0, 0][..]), "a TrueType font");
        assert!(built.site.page.contains("font-size:8px") && built.site.page.contains("font-size:80px"));
        assert!(built.site.page.contains(&format!("url(\"{FONT_FILE}\")")));
        assert!(built.summary.contains("1 glyph without a character is"), "A.alt has no code point: {}", built.summary);

        let given = Request { text: Some("A<b>\n".into()), ..Request::default() };
        let built = build(&mut s, &given).unwrap();
        assert!(built.site.page.contains("A&lt;b&gt; "), "escaped, and the line break is a space");
    }

    #[test]
    fn a_text_or_tab_with_nothing_to_show_is_refused() {
        let mut s = session();
        let refused = |s: &mut Session, r: Request| build(s, &r).unwrap_err();
        assert!(refused(&mut s, Request { text: Some(" \t".into()), ..Request::default() }).contains("no character"));
        assert!(refused(&mut s, Request { text: Some("a".repeat(MAX_TEXT_CHARS + 1)), ..Request::default() }).contains("at most 500"));
        assert!(refused(&mut s, Request { tab: Some("other".into()), ..Request::default() }).contains("give `text`"));
        assert!(refused(&mut s, Request { tab: Some(String::new()), ..Request::default() }).contains("tab id"));
        assert!(!refused(&mut s, Request { text: Some("A".into()), instance: Some("Nowhere".into()), ..Request::default() }).is_empty());
        assert!(!refused(&mut Session::new(), Request { text: Some("A".into()), ..Request::default() }).is_empty());
    }

    #[test]
    fn the_first_exported_static_instance_is_shown() {
        let mut font = Font::new("Test");
        assert_eq!(default_instance(&font), None);
        let instance = |name: &str, exports: bool| Instance { name: name.into(), exports, ..Instance::default() };
        font.instances = vec![instance("Off", false), instance("", true), instance("Bold", true)].into();
        assert_eq!(default_instance(&font).as_deref(), Some("#1"), "an unnamed one by its position");
        font.instances = vec![instance("Off", false), instance("Off Too", false)].into();
        assert_eq!(default_instance(&font).as_deref(), Some("Off"));
    }
}
