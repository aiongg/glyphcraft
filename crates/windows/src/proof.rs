//! 22.2.6 Proof: sheets of the font as it is now. At the left each kind of sheet as a small page and what the chosen one
//! can show, at the right all its pages below each other.

mod family;
mod left;
mod pages;
mod thumbs;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use egui::{Rect, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::preview_shapers::{PreviewPlace, text_shaper};
use glyphcraft_kit::state::Features;
use glyphcraft_kit::{Cx, Direction as Way, FilePick, Part, Room, Value, gap, json, plain, t, way};
use glyphcraft_textlayout::layout::{LENGTH_RANGE, Options, layout};
use glyphcraft_textlayout::preview::base_is_rtl;
use glyphcraft_textlayout::{Direction, Item, MAX_PREVIEW_ITEMS, Shaping, Text, tag};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::beside::Beside;
use glyphcraft_widgets::print::Print;
use glyphcraft_widgets::sample_word::StyleWords;

use crate::all_glyphs;

/// The sheets: the name of each and the layout of the engine it is.
const SHEETS: [(&str, &str); 8] = [
    ("All Glyphs", "palette"),
    ("Selected Glyphs", "outline"),
    ("Sizes", "waterfall"),
    ("Text", "text"),
    ("Features", "feature-samples"),
    ("Hints and Zones", "zones"),
    ("Side by Side", "pair"),
    ("Current Line", "placed"),
];
const ALL: usize = 0;
const SELECTED: usize = 1;
const SIZES: usize = 2;
const TEXT: usize = 3;
const FEATURES: usize = 4;
const HINTS: usize = 5;
const BESIDE: usize = 6;
const LINE: usize = 7;
/// The sizes the current line is printed in, in points.
const LINE_SIZES: [f64; 6] = [18.0, 24.0, 36.0, 48.0, 72.0, 144.0];
const LINE_SIZE: usize = 4;
/// The room around the current line on its sheet, in points.
const MARGIN: f64 = 36.0;
/// The room of the line at the foot of a page.
const FOOT_ROOM: f64 = 24.0;
/// The sizes of the sheet of sizes, in points.
const LADDER: [f64; 12] = [72.0, 60.0, 48.0, 36.0, 30.0, 24.0, 18.0, 14.0, 12.0, 10.0, 8.0, 6.0];
/// The sizes a person can give: how many, and from how small to how large, in points.
const MOST_SIZES: usize = 64;
const SIZE_RANGE: std::ops::RangeInclusive<f64> = 4.0..=500.0;
/// The size of the examples of features, and the sizes of the two fonts side by side, in points.
const FEATURE_SIZE: f64 = 24.0;
const PAIR_SIZES: [f64; 7] = [36.0, 28.0, 22.0, 18.0, 14.0, 11.0, 9.0];
/// The words a sheet starts with when the font has their letters.
const SIZES_WORDS: &str = "The quick brown fox jumps over the lazy dog";
const TEXT_WORDS: &str = "Typography is the work of arranging letters so that written words can be read with ease. A page of text shows what single letters hide: an even gray, or spots that are too dark, a gap that opens in the middle of a word, a letter that leans.";
const PAIR_WORDS: &str = "Hamburg";
/// The longest text that is set in several sizes and columns.
const LONGEST_REPEATED: usize = 1500;
/// The papers: the name shown, the name kept, the width and height.
const PAPERS: [(&str, &str, [f64; 2]); 3] =
    [("US Letter", "letter", [612.0, 792.0]), ("A4", "a4", [595.276, 841.89]), ("A3", "a3", [841.89, 1190.551])];
/// The regions that print on Letter.
const LETTER_REGIONS: [&str; 8] = ["US", "CA", "MX", "CL", "CO", "VE", "PH", "PR"];
/// The width of the left side.
const LEFT: f32 = 318.0;

/// What the pages of the current line were set from.
#[derive(Clone, PartialEq)]
struct Set {
    revision: u64,
    letters: Vec<String>,
    /// The letters shown in another master than `master`, by their places.
    own: BTreeMap<usize, String>,
    master: String,
    direction: Way,
    features: Features,
    page: [f64; 2],
    size: f64,
    color: bool,
    parts: LineParts,
}

/// What the letters of the current line show.
#[derive(Clone, Copy, PartialEq)]
struct LineParts {
    filled: bool,
    nodes: bool,
    guides: bool,
}

impl Default for LineParts {
    fn default() -> LineParts {
        LineParts { filled: true, nodes: false, guides: false }
    }
}

/// The master or instance the sheet shows.
#[derive(Clone, PartialEq)]
struct Shown {
    style: all_glyphs::Style,
    name: String,
}

/// The parts of a page of one glyph.
#[derive(Clone, Copy, PartialEq)]
struct Parts {
    filled: bool,
    nodes: bool,
    anchors: bool,
    metrics: bool,
    names: bool,
}

impl Default for Parts {
    fn default() -> Parts {
        Parts { filled: false, nodes: true, anchors: false, metrics: true, names: true }
    }
}

/// Everything the pages depend on; what the sheet does not use stays empty.
#[derive(Clone, PartialEq, Default)]
struct Want {
    sheet: usize,
    revision: u64,
    page: [f64; 2],
    shown: Option<Shown>,
    color: bool,
    names: bool,
    codes: bool,
    widths: bool,
    parts: Option<Parts>,
    text: String,
    glyphs: Vec<String>,
    line: Option<Set>,
    /// The instances of All Instances; empty for every other sheet.
    family: Vec<family::Instance>,
    other: Option<PathBuf>,
    sizes: Vec<f64>,
}

/// Pages that were made.
struct Made {
    /// Tells them from all that were made before.
    version: u64,
    pdf: Arc<Vec<u8>>,
    pages: usize,
    asked: Arc<Value>,
}

/// The text, the instances and the paper of All Instances.
type Family = (String, Vec<family::Instance>, [f64; 2]);

/// The instances that are exported, as All Instances lists them.
fn instances(font: &Font) -> Vec<family::Instance> {
    let exported = font.instances.iter().enumerate().filter(|(_, one)| one.kind.is_none());
    exported
        .map(|(index, one)| {
            let location = one.location.in_order(&font.axes).iter().copied().collect();
            let name = if one.name.is_empty() { format!("#{index}") } else { one.name.clone() };
            family::Instance { index, name, location }
        })
        .collect()
}

/// Why there is no request: the styles are not read yet, or a short reason.
type Request = Result<Arc<Value>, &'static str>;
const PENDING: &str = "";

#[derive(Default)]
pub struct Proof {
    of: Option<u64>,
    /// `None` until the window knows which sheet it opens with.
    sheet: Option<usize>,
    paper: usize,
    landscape: bool,
    /// Color as it was switched; `None` for the usual of the sheet.
    color: Option<bool>,
    /// Names under the glyphs of All Glyphs are left out.
    nameless: bool,
    /// Code points and widths under the glyphs of All Glyphs.
    codes: bool,
    widths: bool,
    parts: Parts,
    line_parts: LineParts,
    style: Option<usize>,
    /// The sheet Text shows all instances.
    family: bool,
    /// The words of Sizes, Text and Side by Side; `None` until the sheet is first shown.
    texts: [Option<String>; 3],
    /// The chosen size of the current line, `None` for the usual one.
    line_size: Option<usize>,
    /// The sizes of Sizes as they are typed; `None` until the sheet is first shown.
    sizes: Option<String>,
    styles: Asked,
    choices: Asked,
    words: StyleWords,
    /// The font the other one is printed beside.
    other: Rc<RefCell<Option<PathBuf>>>,
    /// What the request was built from, the request, and its number.
    want: Option<(Want, Request, u64)>,
    made: Beside<Made>,
    pages: pages::Pages,
    thumbs: thumbs::Thumbs,
    /// Why saving did not work.
    said: Rc<RefCell<String>>,
    /// The print dialog while it is open.
    print: Option<Print>,
    /// Whether any glyph has color, and the state of the font that was looked at.
    colored: Option<(u64, bool)>,
    /// Whether the font has hints or zones, and the state of the font that was looked at.
    hinted: Option<(u64, bool)>,
    /// The face of the window in base64, which the labels on the pages are drawn with.
    face: Option<Option<String>>,
}

impl Part for Proof {
    fn room(&self) -> Room {
        Room::Size([640.0, 480.0])
    }

    /// The next opening chooses its sheet anew.
    fn closed(&mut self, _cx: &Cx<'_>) {
        let (texts, sizes) = (std::mem::take(&mut self.texts), self.sizes.take());
        *self = Proof { of: self.of, texts, sizes, line_size: self.line_size, ..Proof::default() };
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = Proof { of: Some(doc.id), line_size: self.line_size, ..Proof::default() };
        }
        let styles = self.styles.get(ui, cx, "font.proofStyles", &json!({}));
        let styles: Vec<Value> = styles.as_ref().and_then(|answer| answer.get("styles")?.as_array()).cloned().unwrap_or_default();
        if self.sheet.is_none() {
            let Some(kept) = self.choices.get(ui, cx, "font.proofChoices", &json!({})) else { return };
            let word = |key: &str| kept.get(key).and_then(Value::as_str);
            self.paper = word("paper").and_then(|kept| PAPERS.iter().position(|paper| paper.1 == kept)).unwrap_or_else(first_paper);
            let letter = cx.tab().and_then(|tab| tab.open_letter()).is_some();
            let picked = cx.tab().is_none() && !cx.stand.picked.is_empty();
            let last = word("sheet").and_then(|kept| SHEETS.iter().position(|sheet| sheet.0 == kept));
            self.sheet = Some(if letter {
                LINE
            } else if picked {
                SELECTED
            } else {
                last.unwrap_or(ALL)
            });
        }
        if self.style.is_none() && !styles.is_empty() {
            self.style = Some(styles.iter().position(|style| style.get("default").and_then(Value::as_bool) == Some(true)).unwrap_or(0));
        }

        let all = ui.available_rect_before_wrap().expand(gap::m());
        let (wide, turned) = (LEFT.min(all.width()), way::Way::of(all));
        let left = turned.rect(Rect::from_min_size(all.min, vec2(wide, all.height())));
        let right = turned.rect(Rect::from_min_max(pos2(all.left() + wide, all.top()), all.max));

        self.face.get_or_insert_with(|| face(ui));
        self.fill_text(cx);
        self.ask(cx, &styles);
        let (made, stale, why) = self.made(ui, cx);
        ui.push_id(doc.id, |ui| {
            let mut side = ui.new_child(UiBuilder::new().max_rect(left).id_salt("left"));
            self.left(&mut side, cx, left, &styles, made.as_ref().filter(|_| !stale).and_then(|made| made.as_ref().as_ref().ok()));
            let mut side = ui.new_child(UiBuilder::new().max_rect(right).id_salt("right"));
            let shown = made.as_ref().and_then(|made| made.as_ref().as_ref().ok());
            self.pages.show(&mut side, right, self.sheet.unwrap_or(ALL), shown, stale, &why);
        });
        if let Some(print) = &mut self.print
            && !print.show(ui, cx)
        {
            self.print = None;
        }
    }
}

impl Proof {
    fn colored(&mut self, cx: &Cx<'_>) -> bool {
        let revision = cx.doc().map_or(0, |doc| doc.revision);
        if let Some((_, colored)) = self.colored.filter(|(at, _)| *at == revision) {
            return colored;
        }
        let colored = cx.font().is_some_and(|font| {
            font.glyphs.iter().flat_map(|glyph| &glyph.layers).any(|layer| {
                let attrs = &layer.info.attrs;
                attrs.full_color || attrs.color_palette.is_some() || attrs.svg || attrs.sbix_size.is_some()
            })
        });
        self.colored = Some((revision, colored));
        colored
    }

    /// Color as the pages show it.
    fn color(&mut self, cx: &Cx<'_>) -> bool {
        match self.color {
            Some(on) => on,
            None => self.colored(cx),
        }
    }

    fn hinted(&mut self, cx: &Cx<'_>) -> bool {
        let revision = cx.doc().map_or(0, |doc| doc.revision);
        if let Some((_, hinted)) = self.hinted.filter(|(at, _)| *at == revision) {
            return hinted;
        }
        let hinted = cx.font().is_some_and(|font| {
            font.masters.iter().any(|master| !master.zones.is_empty())
                || font.glyphs.iter().flat_map(|glyph| &glyph.layers).any(|layer| layer.info.hints.iter().any(|hint| hint.is_postscript()))
        });
        self.hinted = Some((revision, hinted));
        hinted
    }

    /// Where the words of a sheet are kept.
    fn words_of(sheet: usize) -> Option<(usize, &'static str)> {
        match sheet {
            SIZES => Some((0, SIZES_WORDS)),
            TEXT => Some((1, TEXT_WORDS)),
            BESIDE => Some((2, PAIR_WORDS)),
            _ => None,
        }
    }

    /// Puts the words a sheet starts with into its field: none for a font that lacks some of their letters.
    fn fill_text(&mut self, cx: &Cx<'_>) {
        if self.sheet == Some(SIZES) && self.sizes.is_none() {
            self.sizes = Some(LADDER.map(|size| size.to_string()).join(" "));
        }
        let Some((at, words)) = Self::words_of(self.sheet.unwrap_or(ALL)) else { return };
        let Some(font) = cx.font() else { return };
        let Some(text) = self.texts.get_mut(at).filter(|text| text.is_none()) else { return };
        let has: HashSet<u32> = font.glyphs.iter().flat_map(|glyph| glyph.unicodes.iter().copied()).collect();
        let covered = words.chars().filter(|c| c.is_alphabetic()).all(|c| has.contains(&u32::from(c)));
        *text = Some(if covered { words.to_owned() } else { String::new() });
    }

    /// The glyphs the sheet of selected glyphs shows.
    fn selected(cx: &Cx<'_>) -> Vec<String> {
        match cx.stand.picked.is_empty() {
            true => cx.tab().and_then(|tab| tab.open_letter()).map(str::to_owned).into_iter().collect(),
            false => cx.stand.picked.iter().cloned().collect(),
        }
    }

    /// Why a sheet can't be made now.
    fn unavailable(&mut self, cx: &Cx<'_>, sheet: usize) -> Option<&'static str> {
        match sheet {
            HINTS => (!self.hinted(cx)).then_some("No hints or alignment zones."),
            SELECTED => (cx.stand.picked.is_empty() && cx.tab().and_then(|tab| tab.open_letter()).is_none()).then_some("No glyph is selected."),
            BESIDE => cx.doc().and_then(|doc| doc.path.as_ref()).is_none().then_some("Save the font first."),
            LINE => match cx.tab().zip(cx.line_now()).map(|(tab, at)| tab.lines().get(at).is_some_and(|line| !line.letters.is_empty())) {
                None => Some("No line is open."),
                Some(false) => Some("The current line is empty."),
                Some(true) => None,
            },
            _ => None,
        }
    }

    /// Builds the request anew when what it is made of changed.
    fn ask(&mut self, cx: &Cx<'_>, styles: &[Value]) {
        let want = self.wanted(cx, styles);
        if let Ok(want) = &want
            && self.want.as_ref().is_some_and(|(before, ..)| before == want)
        {
            return;
        }
        let number = self.want.as_ref().map_or(0, |kept| kept.2).wrapping_add(1);
        match want {
            Ok(want) => {
                let request = build(cx, &want).map(|mut request| {
                    if let Some(map) = request.as_object_mut() {
                        map.insert("foot".to_owned(), json!(foot(cx, &want)));
                        if let Some(Some(face)) = &self.face {
                            map.insert("labelFont".to_owned(), json!(face));
                        }
                    }
                    Arc::new(request)
                });
                self.said.borrow_mut().clear();
                self.want = Some((want, request, number));
            }
            Err(why) => self.want = Some((Want { sheet: usize::MAX, ..Want::default() }, Err(why), number)),
        }
    }

    fn wanted(&mut self, cx: &Cx<'_>, styles: &[Value]) -> Result<Want, &'static str> {
        let sheet = self.sheet.unwrap_or(ALL);
        if let Some(why) = self.unavailable(cx, sheet) {
            return Err(why);
        }
        let [short, long] = PAPERS.get(self.paper).map_or([612.0, 792.0], |paper| paper.2);
        let page = if self.landscape { [long, short] } else { [short, long] };
        let revision = cx.doc().map_or(0, |doc| doc.revision);
        let mut want = Want { sheet, revision, page, ..Want::default() };
        if let Some((at, _)) = Self::words_of(sheet) {
            want.text = self.texts.get(at).cloned().flatten().filter(|text| !text.trim().is_empty()).unwrap_or_default();
        }
        if sheet == SIZES {
            want.sizes = sizes_of(self.sizes.as_deref().unwrap_or_default());
            if want.sizes.is_empty() {
                want.sizes = LADDER.to_vec();
            }
        }
        if sheet == BESIDE {
            want.other = Some(self.other.borrow().clone().ok_or("Choose the other font.")?);
            return Ok(want);
        }
        want.color = self.color(cx);
        if sheet == TEXT && self.family {
            let font = cx.font().ok_or("No font is open.")?;
            want.family = instances(font);
            if want.text.is_empty() {
                want.text = TEXT_WORDS.to_owned();
            }
            return Ok(want);
        }
        if sheet == LINE {
            want.line = Some(self.line(cx, page, want.color)?);
            return Ok(want);
        }
        let chosen = styles.get(self.style.unwrap_or(0)).ok_or(PENDING)?;
        let text = |key: &str| chosen.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let style = match chosen.get("index").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()) {
            Some(at) => all_glyphs::Style::Instance(at),
            None => all_glyphs::Style::Master(text("id")),
        };
        want.shown = Some(Shown { style, name: text("label") });
        match sheet {
            ALL => (want.names, want.codes, want.widths) = (!self.nameless, self.codes, self.widths),
            SELECTED => {
                want.parts = Some(self.parts);
                want.glyphs = Self::selected(cx);
            }
            // An empty field: the letters of the selected glyphs.
            SIZES if want.text.is_empty() => {
                let code = |name: &String| cx.font()?.glyph(name)?.unicodes.first().copied().and_then(char::from_u32).filter(|c| !c.is_control());
                want.text = Self::selected(cx).iter().take(200).filter_map(code).collect();
            }
            _ => {}
        }
        Ok(want)
    }

    /// The current line of the tab as it is to be set on paper.
    fn line(&self, cx: &Cx<'_>, page: [f64; 2], color: bool) -> Result<Set, &'static str> {
        let (tab, at) = cx.tab().zip(cx.line_now()).ok_or("No line is open.")?;
        let line = tab.lines().get(at).filter(|line| !line.letters.is_empty()).ok_or("The current line is empty.")?;
        let font = cx.font().ok_or("No font is open.")?;
        let master = line.master.clone().or_else(|| font.masters.first().map(|master| master.id.clone())).ok_or("The font has no master.")?;
        Ok(Set {
            revision: cx.doc().map_or(0, |doc| doc.revision),
            letters: line.letters.iter().take(MAX_PREVIEW_ITEMS).cloned().collect(),
            own: line.own.iter().filter(|(_, id)| font.master(id).is_ok()).map(|(at, id)| (*at, id.clone())).collect(),
            master,
            direction: tab.direction,
            features: tab.features.clone(),
            page,
            size: LINE_SIZES.get(self.line_size.unwrap_or(LINE_SIZE)).copied().unwrap_or(72.0),
            color,
            parts: self.line_parts,
        })
    }

    /// The pages to show, whether they are older than what is wanted, and why there are none.
    fn made(&mut self, ui: &Ui, cx: &Cx<'_>) -> (Option<Rc<Result<Made, String>>>, bool, String) {
        let Some((want, request, number)) = &self.want else { return (None, false, String::new()) };
        let line = want.line.clone();
        let family = (!want.family.is_empty()).then(|| (want.text.clone(), want.family.clone(), want.page));
        let request = match request {
            Ok(request) => Arc::clone(request),
            Err(why) => return (None, false, (*why).to_owned()),
        };
        let made = self.made.get(ui, cx, &number.to_string(), move |session| make(session, request, line, family));
        let (made, stale) = match made {
            Some(made) => (Some(made), false),
            None => (self.made.last(cx), true),
        };
        match made.as_deref() {
            Some(Err(why)) if !stale => (None, false, why.clone()),
            Some(Err(_)) => (None, true, String::new()),
            _ => (made, stale, String::new()),
        }
    }
}

/// The sizes in `words`, parted by spaces or commas; what is no size in range is left out.
fn sizes_of(words: &str) -> Vec<f64> {
    let parts = words.split(|c: char| c.is_whitespace() || c == ',' || c == ';');
    parts.filter_map(|word| word.parse::<f64>().ok()).filter(|size| SIZE_RANGE.contains(size)).take(MOST_SIZES).collect()
}

/// The regular face the window is written in.
fn face(ui: &Ui) -> Option<String> {
    ui.ctx().fonts(|fonts| {
        let all = fonts.definitions();
        let name = all.families.get(&egui::FontFamily::Proportional)?.first()?;
        Some(base64::engine::general_purpose::STANDARD.encode(all.font_data.get(name)?.font.as_ref()))
    })
}

/// The paper of the computer's region, for the first use.
fn first_paper() -> usize {
    let own = ["LC_ALL", "LC_PAPER"].iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()));
    let locale = own.or_else(sys_locale::get_locale).unwrap_or_default();
    let region = locale.split(['.', '@']).next().unwrap_or_default().split(['_', '-']).skip(1).find(|part| part.len() == 2);
    usize::from(!region.is_some_and(|region| LETTER_REGIONS.iter().any(|one| one.eq_ignore_ascii_case(region))))
}

/// The text of the line at the foot of the pages: the font and its style. Side by Side names its fonts in its columns.
fn foot(cx: &Cx<'_>, want: &Want) -> String {
    let (Some(font), None) = (cx.font(), &want.other) else { return String::new() };
    let style = match &want.line {
        Some(set) => font.master(&set.master).ok().map(|master| master.name.as_str()),
        None => want.shown.as_ref().map(|shown| shown.name.as_str()),
    };
    format!("{} {}", font.family_name, style.unwrap_or_default()).trim().to_owned()
}

/// The request for `font.proof` that prints what is wanted.
fn build(cx: &Cx<'_>, want: &Want) -> Result<Value, &'static str> {
    let layout = SHEETS.get(want.sheet).map_or("palette", |sheet| sheet.1);
    let page = want.page;
    if let Some(other) = &want.other {
        let own = cx.doc().and_then(|doc| doc.path.clone()).ok_or("Save the font first.")?;
        let words = if want.text.is_empty() { PAIR_WORDS } else { &want.text };
        return Ok(json!({ "layout": layout, "format": "pdf", "pageSize": page, "fonts": [own, other], "text": words, "sizes": PAIR_SIZES }));
    }
    let font = cx.font().ok_or("No font is open.")?;
    if !want.family.is_empty() {
        // The lines are set beside the window.
        return Ok(json!({ "document": true, "layout": "placed", "format": "pdf", "pageSize": page, "color": want.color }));
    }
    if let Some(set) = &want.line {
        // The letters are set beside the window: their features are compiled there.
        return Ok(json!({ "document": true, "layout": layout, "format": "pdf", "pageSize": page, "color": set.color }));
    }
    let shown = want.shown.as_ref().ok_or(PENDING)?;
    if want.sheet == ALL {
        let sheet = all_glyphs::Sheet {
            revision: want.revision,
            style: shown.style.clone(),
            style_name: shown.name.clone(),
            page,
            color: want.color,
            names: want.names,
            codes: want.codes,
            widths: want.widths,
        };
        return all_glyphs::request(cx, font, &sheet);
    }
    let mut asked = json!({ "document": true, "layout": layout, "format": "pdf", "pageSize": page, "color": want.color });
    let mut put = |key: &str, value: Value| {
        if let Some(map) = asked.as_object_mut() {
            map.insert(key.to_owned(), value);
        }
    };
    match &shown.style {
        all_glyphs::Style::Instance(_) => put("instance", json!(shown.name)),
        all_glyphs::Style::Master(id) => put("master", json!(id)),
    }
    if let Some(parts) = want.parts {
        put("glyphs", json!(want.glyphs));
        put(
            "glyphPage",
            json!({
                "filled": parts.filled,
                "nodes": parts.nodes,
                "coordinates": false,
                "anchors": parts.anchors,
                "metrics": parts.metrics,
                "names": parts.names,
                "drawn": true,
            }),
        );
    }
    if want.sheet == SIZES {
        put("sizes", json!(want.sizes));
        put("oneLine", json!(true));
    }
    if want.sheet == FEATURES {
        put("size", json!(FEATURE_SIZE));
    }
    if want.sheet == TEXT && !want.text.is_empty() && want.text.chars().count() <= LONGEST_REPEATED {
        // One text in several sizes, in one column and in several.
        let again = |times: usize| vec![want.text.as_str(); times].join(" ");
        put(
            "runs",
            json!([
                { "text": want.text, "size": 14 },
                { "text": format!("\n\n{}", want.text), "size": 11 },
                { "text": again(3), "size": 9, "columns": 2 },
                { "text": want.text, "size": 11 },
                { "text": again(4), "size": 7.5, "columns": 3 },
            ]),
        );
    } else if !want.text.is_empty() {
        put("text", json!(want.text));
    }
    Ok(asked)
}

/// The styles and sheets that print the line of `set` as the tab shows it: the lines of the engine's text layout on as many
/// sheets as they need.
fn set_line(session: &mut Session, set: &Set, one_sheet: bool) -> Result<Value, &'static str> {
    const UNSET: &str = "The line cannot be set.";
    // While the code has errors the lines are set with what is right in it.
    let place = PreviewPlace::Master(set.master.clone());
    let shaper = if set.features.any() { text_shaper(session, &place).ok().and_then(Result::ok).map(|made| made.shaper) } else { None };
    let active: Vec<_> = set.features.on.iter().filter_map(|on| tag(on)).collect();
    let localized = set.features.language.as_ref().and_then(|(script, language)| Some((tag(script)?, tag(language)?)));
    let font = session.font().map_err(|_| UNSET)?;
    let upm = f64::from(font.units_per_em).max(1.0);
    let scale = set.size / upm;
    let [width, height] = set.page;
    let typed: String = set.letters.iter().filter_map(|name| font.glyph(name)?.unicodes.first().copied().and_then(char::from_u32)).collect();
    let rtl = match set.direction {
        Way::Automatic => base_is_rtl(&typed, None),
        way => way == Way::RightToLeft,
    };
    let mut text = Text::with_limit(MAX_PREVIEW_ITEMS).map_err(|_| UNSET)?;
    text.insert(0, set.letters.iter().map(|name| Item::glyph(name)).collect()).map_err(|_| UNSET)?;
    let options = Options {
        direction: if rtl { Direction::Rtl } else { Direction::Ltr },
        // Figures and Latin words keep their order in a line from right to left, and letters join as on the page.
        bidi: set.direction == Way::Automatic,
        cursive: true,
        shaping: shaper.as_ref().map(|shaper| Shaping { shaper: shaper.as_ref(), active: &active, localized }),
        line_width: ((width - 2.0 * MARGIN) / scale).clamp(*LENGTH_RANGE.start(), *LENGTH_RANGE.end()),
        break_opportunities: true,
        masters: Some(&set.own),
        ..Options::default()
    };
    let laid = layout(font, &set.master, &text, &options).map_err(|_| UNSET)?;
    let step = (laid.line_height * scale).max(1.0);
    let first = MARGIN + laid.ascender * scale;
    // At least one line on a sheet, however large it is.
    let room = ((height - MARGIN - FOOT_ROOM - 0.3 * set.size - first) / step).max(0.0) as usize + 1;
    let room = if one_sheet { laid.lines.len().max(1) } else { room };
    let mut lines: Vec<Vec<(&str, f64, f64, usize)>> = vec![Vec::new(); laid.lines.len()];
    // The masters in use; the line's own is the first.
    let mut styles: Vec<&str> = vec![&set.master];
    for own in set.own.values() {
        if !styles.contains(&own.as_str()) {
            styles.push(own);
        }
    }
    for (at, placed) in laid.placed.iter().enumerate() {
        let style = set.own.get(&at).and_then(|own| styles.iter().position(|style| style == own)).unwrap_or(0);
        let Some(line) = lines.get_mut(placed.line) else { continue };
        let base = placed.line as f64 * laid.line_height;
        line.extend(placed.glyph.iter().map(|glyph| (&**glyph, placed.x, placed.y + base, style)));
        line.extend(placed.extra.iter().map(|(glyph, x, y)| (&**glyph, *x, *y + base, style)));
    }
    let lengths: Vec<f64> = laid.lines.iter().map(|line| line.length).collect();
    let sheets: Vec<Value> = lines
        .chunks(room)
        .zip(lengths.chunks(room))
        .map(|(sheet, lengths)| {
            let lines: Vec<Value> = sheet
                .iter()
                .zip(lengths)
                .enumerate()
                .filter(|(_, (line, _))| !line.is_empty())
                .flat_map(|(at, (line, length))| {
                    // A line from right to left ends at 0.
                    let (left, x) = if rtl { (-length, width - MARGIN - length * scale) } else { (0.0, MARGIN) };
                    // The letters of each master are a line of their own, at the same place.
                    let of = |style: usize| {
                        let line = || line.iter().filter(move |one| one.3 == style);
                        line().next()?;
                        Some(json!({
                            "style": style,
                            "size": set.size,
                            "at": [x, first + at as f64 * step],
                            "glyphs": line().map(|one| one.0).collect::<Vec<_>>(),
                            "offsets": line().map(|one| one.1 - left).collect::<Vec<_>>(),
                            "raised": line().map(|one| one.2).collect::<Vec<_>>(),
                        }))
                    };
                    (0..styles.len()).filter_map(of).collect::<Vec<Value>>()
                })
                .collect();
            json!({ "lines": lines })
        })
        .collect();
    Ok(json!({
        "styles": styles.iter().map(|master| json!({ "master": master })).collect::<Vec<_>>(),
        "sheets": sheets,
        "filled": set.parts.filled,
        "nodes": set.parts.nodes,
        "guides": set.parts.guides,
    }))
}

fn choose(cx: &Cx<'_>, other: Rc<RefCell<Option<PathBuf>>>) {
    let kinds = vec![(t("Fonts").to_owned(), vec!["glyphcraft", "glyphs", "ufo", "designspace", "ttf", "otf"])];
    let pick = FilePick { saves: false, title: t("Choose Font").to_owned(), kinds, name: None };
    cx.pick(pick, move |_, path| {
        *other.borrow_mut() = Some(path.to_path_buf());
        None
    });
}

/// Makes the pages, on a thread beside the window. `line` is the one that the request lacks.
fn make(session: &mut Session, mut request: Arc<Value>, line: Option<Set>, family: Option<Family>) -> Result<Made, String> {
    if let Some((text, instances, page)) = family {
        let master = session.font().map_err(|e| plain(&e))?.masters.first().map(|master| master.id.clone()).ok_or("The font has no master.")?;
        let placed = family::placed(session, &text, &instances, &master, page)?;
        if let Some(map) = Arc::make_mut(&mut request).as_object_mut() {
            map.insert("placed".to_owned(), placed);
        }
    }
    if let Some(set) = line {
        let placed = set_line(session, &set, false)?;
        if let Some(map) = Arc::make_mut(&mut request).as_object_mut() {
            map.insert("placed".to_owned(), placed);
        }
    }
    static MADE: AtomicU64 = AtomicU64::new(0);
    let version = MADE.fetch_add(1, Ordering::Relaxed);
    let (pdf, pages) = match request.get("fonts") {
        Some(_) => several(session, &request, version)?,
        None => {
            let reply = session.query("font.proof", &request).map_err(|e| plain(&e))?;
            let proof = reply.pointer("/proofs/0").ok_or("No page was made.")?;
            let data = proof.get("dataBase64").and_then(Value::as_str).ok_or("No page was made.")?;
            let pdf = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("The pages cannot be read: {e}"))?;
            (pdf, pages_of(proof.get("pages")))
        }
    };
    Ok(Made { version, pdf: Arc::new(pdf), pages, asked: request })
}

fn pages_of(value: Option<&Value>) -> usize {
    value.and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
}

/// The pages of several fonts. The engine writes them beside the fonts unless it gets a file, so they go through one of
/// their own, which is removed again.
fn several(session: &mut Session, request: &Value, version: u64) -> Result<(Vec<u8>, usize), String> {
    if cfg!(target_arch = "wasm32") {
        return Err("Fonts side by side cannot be shown in the browser.".to_owned());
    }
    let path = std::env::temp_dir().join(format!("glyphcraft-proof-{}-{version}.pdf", std::process::id()));
    let mut request = request.clone();
    if let Some(map) = request.as_object_mut() {
        map.insert("output".to_owned(), json!(path));
    }
    let reply = session.query("font.proof", &request).map_err(|e| plain(&e));
    let pdf = std::fs::read(&path);
    let _ = std::fs::remove_file(&path);
    let reply = reply?;
    let pdf = pdf.map_err(|e| format!("The pages cannot be read: {e}"))?;
    Ok((pdf, pages_of(reply.pointer("/proofs/0/pages"))))
}

/// `line` makes an SVG of the current line: all of it on one sheet.
fn save(cx: &Cx<'_>, said: Rc<RefCell<String>>, mut request: Value, line: Option<Set>) {
    let kind = if line.is_some() { "svg" } else { "pdf" };
    let kinds = vec![(kind.to_uppercase(), vec![kind])];
    let pick = FilePick { saves: true, title: t("Save Proof").to_owned(), kinds, name: Some(format!("proof.{kind}")) };
    cx.pick(pick, move |session, path| {
        if let Some(map) = request.as_object_mut() {
            map.insert("output".to_owned(), json!(path));
        }
        if let Some(set) = &line {
            let placed = match set_line(session, set, true) {
                Ok(placed) => placed,
                Err(why) => {
                    *said.borrow_mut() = why.to_owned();
                    return None;
                }
            };
            if let Some(map) = request.as_object_mut() {
                map.insert("placed".to_owned(), placed);
                map.insert("format".to_owned(), json!("svg"));
            }
        }
        let reply = session.query("font.proof", &request);
        *said.borrow_mut() = reply.err().map(|e| plain(&e)).unwrap_or_default();
        None
    });
}

/// Keeps the sheet or the paper for the next time.
fn keep(cx: &Cx<'_>, choice: Value) {
    cx.work(move |session, _, _| session.execute("font.setProofChoices", &choice).err().map(|e| plain(&e)));
}
