//! Proof: a page of real text in the font, to read and to print. A press on a letter leads to Edit with that letter, to
//! draw it or to space it, and Escape comes back to the same spot.
//!
//! | Module | Holds |
//! |---|---|
//! | [`texts`] | the texts of the pages, for the scripts of the font |
//! | [`page`] | the paper: paragraphs, their sizes, the lines, the letter one presses |
//! | [`styles`] | the styles that show below each other |
//! | [`set`] | a text set in the font with its features, at any weight |
//! | [`colors`] | the letters in their colors |
//! | [`lacking`] | the sign and the words for letters without a picture at a weight |
//! | [`effects`] | what a feature changes, shown in a few letters |
//! | [`pane`] | the right pane: the pages, the text, the features |

pub mod colors;
pub mod effects;
pub mod lacking;
pub mod page;
pub mod pane;
pub mod set;
pub mod styles;
pub mod texts;

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align2, Key, Response, Ui, pos2, vec2};
use serde_json::{Value, json};

use self::colors::Colors;
use self::effects::Effects;
use self::page::{Block, Mark, Sheet};
use self::set::Shapers;
use self::styles::Styles;
use super::kit::{self, Hint, Icon, icon};
use super::shared::mine::Texts;
use super::shared::order::Kind;
use super::shared::pan::{self, Move};
use super::shared::words::{Drawn, PICKER, Words};
use super::tokens::{Look, font, gap, size};
use super::{Parts, Place, PlaceCx, PlaceDef, Press};

craft::ui::words! {
    /// The words of Proof.
    pub struct ProofWords {
        /// The place's name in the bar.
        title: "glyphcraftProof.title" = "Proof";
        paper: "glyphcraftProof.paper" = "Letters and paper exchanged";
        one: "glyphcraftProof.one" = "One weight";
        all: "glyphcraftProof.all" = "Every weight";
        /// The same two in a font with styles of other widths, slants or sizes too.
        one_style: "glyphcraftProof.oneStyle" = "One style";
        all_styles: "glyphcraftProof.allStyles" = "Every style";
        /// Below the last style of the page: the font has `{count}` that do not show.
        styles_more: "glyphcraftProof.stylesMore" = "{count} more styles";
        black: "glyphcraftProof.black" = "Black";
        color: "glyphcraftProof.color" = "Color";
        /// Before Edit and its tool Space: where a press on a letter leads.
        opens: "glyphcraftProof.opens" = "A click opens";
        size: "glyphcraftProof.size" = "Size of the text";
        print: "glyphcraftProof.print" = "Print or PDF…";
        pages: "glyphcraftProof.pages" = "Pages";
        story: "glyphcraftProof.story" = "Story";
        languages: "glyphcraftProof.languages" = "Languages";
        capitals: "glyphcraftProof.capitals" = "Capitals and figures";
        sizes: "glyphcraftProof.sizes" = "One line, many sizes";
        letters: "glyphcraftProof.letters" = "Each letter in words";
        own: "glyphcraftProof.own" = "My text";
        text: "glyphcraftProof.text" = "Text";
        text_field: "glyphcraftProof.textField" = "Text of the page";
        /// Under the field of the text.
        text_note: "glyphcraftProof.textNote" = "An empty line begins a paragraph.";
        first: "glyphcraftProof.first" = "As it was at first";
        features: "glyphcraftProof.features" = "Features";
        no_features: "glyphcraftProof.noFeatures" = "This font has none to switch";
        reading: "glyphcraftProof.reading" = "Reading the features…";
        /// `{count}` features that change nothing on the page.
        more: "glyphcraftProof.more" = "{count} that change nothing here";
        less: "glyphcraftProof.less" = "Only those that change this page";
        /// On the paper of My text before anything was typed.
        empty: "glyphcraftProof.empty" = "Type or paste a text on the right";
        nothing: "glyphcraftProof.nothing" = "Nothing to show here";
        /// Over the page: `{letters}` are the letters with their weights, `j (Light, Medium)`.
        no_blend: "glyphcraftProof.noBlend" = "No picture where the sign stands: the drawings of {letters} do not blend";
        no_drawing: "glyphcraftProof.noDrawing" = "No picture where the sign stands: there is no drawing of {letters}";
        cut: "glyphcraftProof.cut" = "Only the first part of the page is printed: it is longer than the Print dialog takes";
        key_click: "glyphcraftProof.keyClick" = "Click";
        /// `{place}` is Edit, or its tool Space.
        key_open: "glyphcraftProof.keyOpen" = "open the letter in {place}";
        key_type: "glyphcraftProof.keyType" = "type";
        key_page: "glyphcraftProof.keyPage" = "page";
        key_print: "glyphcraftProof.keyPrint" = "print";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "proof", title, key: None, group: None, shows: true, make: || Box::new(Proof::default()) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<ProofWords>().title.as_str().to_string()
}

/// How far the slider makes the sizes of a page smaller and larger.
const ZOOM: std::ops::RangeInclusive<f32> = 0.5..=2.0;
/// Most features kept switched.
const MAX_SWITCHED: usize = 200;
/// How many passes a wish for the keyboard lasts when its field does not show.
const WISH: u8 = 6;

/// The pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Story,
    Languages,
    Capitals,
    Sizes,
    Letters,
    Own,
}

impl Page {
    const ALL: [Page; 6] = [Page::Story, Page::Languages, Page::Capitals, Page::Sizes, Page::Letters, Page::Own];

    /// Its name in what is kept.
    pub fn id(self) -> &'static str {
        match self {
            Page::Story => "story",
            Page::Languages => "languages",
            Page::Capitals => "capitals",
            Page::Sizes => "sizes",
            Page::Letters => "letters",
            Page::Own => "own",
        }
    }

    fn of(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.id() == id)
    }

    fn name(self, words: &ProofWords) -> &str {
        match self {
            Page::Story => words.story.as_str(),
            Page::Languages => words.languages.as_str(),
            Page::Capitals => words.capitals.as_str(),
            Page::Sizes => words.sizes.as_str(),
            Page::Letters => words.letters.as_str(),
            Page::Own => words.own.as_str(),
        }
    }
}

/// Where a press on a letter leads: to Edit, with Select or with its Space tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum To {
    #[default]
    Edit,
    Space,
}

impl To {
    fn id(self) -> &'static str {
        match self {
            To::Edit => "edit",
            To::Space => "space",
        }
    }

    /// The button of Edit's tool, for [`super::Seen::tool`].
    fn tool(self) -> Option<&'static str> {
        (self == To::Space).then_some("space")
    }

    fn title(self, ui: &Ui) -> String {
        match self {
            To::Edit => (super::edit::DEF.title)(ui),
            To::Space => Env::of(ui).words::<super::edit::EditWords>().space.as_str().to_string(),
        }
    }
}

/// The paragraphs of a page, and what they were made of.
struct Made {
    page: Page,
    text: String,
    /// What was drawn of the font.
    words: Rc<Drawn>,
    blocks: Rc<Vec<Block>>,
}

/// The state of one instance of Proof.
pub struct Proof {
    page: Page,
    /// The texts one changed on this computer, and the ones the font keeps; the others are the ones of [`texts`].
    own: HashMap<Page, String>,
    kept: Texts,
    /// The list the words come from.
    words: Words,
    /// The first texts of the pages, for what is drawn of the font.
    first: Option<(Rc<Drawn>, HashMap<Page, String>)>,
    zoom: f32,
    /// The letters have the paper's colour and the paper the letters'.
    turned: bool,
    colors: Colors,
    every: bool,
    to: To,
    /// The features switched on or off; the others are as applications have them.
    features: BTreeMap<String, bool>,
    /// The features that change nothing on the page show as well.
    more: bool,
    /// The field of the text wants the keyboard: for so many passes.
    wish: u8,
    /// Print was asked for by its key or from the menu.
    prints: bool,
    /// The letter one pressed last.
    mark: Option<Mark>,
    shapers: Shapers,
    styles: Styles,
    effects: Effects,
    made: Option<Made>,
    sheet: Option<Sheet>,
}

impl Default for Proof {
    fn default() -> Self {
        Proof {
            page: Page::default(),
            own: HashMap::new(),
            kept: Texts::new("proof.texts", texts::MAX_TEXT),
            words: Words::default(),
            first: None,
            zoom: 1.0,
            turned: false,
            colors: Colors::default(),
            every: false,
            to: To::default(),
            features: BTreeMap::new(),
            more: false,
            wish: 0,
            prints: false,
            mark: None,
            shapers: Shapers::default(),
            styles: Styles::default(),
            effects: Effects::default(),
            made: None,
            sheet: None,
        }
    }
}

impl Proof {
    /// The text of the page that shows.
    fn text(&mut self, cx: &PlaceCx<'_>) -> String {
        if let Some(kept) = self.kept.get(&cx.view.doc.font, self.page.id()) {
            return kept;
        }
        if let Some(own) = self.own.get(&self.page) {
            return own.clone();
        }
        let words = self.words.drawn(cx);
        if !self.first.as_ref().is_some_and(|(seen, _)| Rc::ptr_eq(seen, &words)) {
            self.first = Some((Rc::clone(&words), HashMap::new()));
        }
        let page = self.page;
        match &mut self.first {
            Some((_, texts)) => texts.entry(page).or_insert_with(|| texts::first(&cx.view.doc, page, &words)).clone(),
            None => String::new(),
        }
    }

    fn turn_to(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.mark = None;
        }
    }

    /// The page before or after the one that shows.
    fn next_page(&mut self, by: isize) {
        let now = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
        if let Some(page) = now.checked_add_signed(by).and_then(|i| Page::ALL.get(i).copied()) {
            self.turn_to(page);
        }
    }

    /// Opens the Print dialog with this page, at the held weight.
    fn print(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ProofWords>();
        let (runs, whole) = self.runs(cx);
        if runs.is_empty() {
            cx.say(words.nothing.as_str());
            return;
        }
        let color = self.colors.some(&cx.view.doc.font) && !self.colors.black;
        let mut params = json!({ "layout": "sampleText", "runs": runs, "color": color });
        if let (Some(weight), Some(params)) = (cx.view.weight(), params.as_object_mut()) {
            // A weight nobody drew is one of the font's instances.
            match &weight.drawn {
                Some(master) => params.insert("master".into(), json!(master)),
                None => params.insert("instance".into(), json!(weight.name)),
            };
        }
        if !whole {
            cx.say(words.cut.as_str());
        }
        cx.fire(CommandRef::with_params(crate::dialogs::print::ID, params));
    }
}

/// The button that prints: its icon and its words.
fn print_button(ui: &mut Ui, words: &str) -> bool {
    let look = Look::of(ui);
    let wide = kit::lay(ui.painter(), words, font(size::TEXT), look.text).size().x;
    let rect = ui.allocate_space(vec2(wide + size::icon() + gap::S + 2.0 * gap::S, size::control())).1;
    let response = kit::press(ui, rect, ui.scope_id().with("print"), words, true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    let at = egui::Rect::from_center_size(pos2(rect.left() + gap::S + size::icon() / 2.0, rect.center().y), egui::Vec2::splat(size::icon()));
    icon::paint(ui.painter(), at, Icon::Print, size::icon(), look.icon);
    kit::say(ui, pos2(rect.right() - gap::S, rect.center().y), Align2::RIGHT_CENTER, words, font(size::TEXT), look.text);
    response.on_hover_text(kit::controls::shortcut(ui.ctx(), "Ctrl P")).clicked()
}

impl Place for Proof {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { left: false, ..Parts::ALL }
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ProofWords>();
        if kit::icon_button(ui, Icon::Dark, words.paper.as_str(), "", Some(self.turned), true).clicked() {
            self.turned = !self.turned;
        }
        let room = ui.available_width();
        if cx.view.doc.facts.weights && self.page != Page::Letters {
            let (one, all) = if cx.view.doc.scales.is_empty() { (&words.one, &words.all) } else { (&words.one_style, &words.all_styles) };
            let choices = [(false, one.as_str(), ""), (true, all.as_str(), "")];
            if let Some(every) = kit::segments(ui, self.every, &choices) {
                self.every = every;
                self.mark = None;
            }
        }
        let some = self.colors.some(&cx.view.doc.font);
        // Black beside Color takes as much as this.
        let room = if some { room - 130.0 } else { room };
        if some && let Some(black) = kit::segments(ui, self.colors.black, &[(false, words.color.as_str(), ""), (true, words.black.as_str(), "")]) {
            self.colors.black = black;
        }
        if self.page == Page::Letters && room > 620.0 + PICKER && self.words.picker(ui, cx) {
            self.mark = None;
        }
        // A narrow window keeps the choice and gives up the words before it.
        if room > 620.0 {
            let look = Look::of(ui);
            let label = kit::lay(ui.painter(), words.opens.as_str(), font(size::TEXT), look.quiet);
            let rect = ui.allocate_space(vec2(label.size().x, size::control())).1;
            ui.painter().galley(Align2::LEFT_CENTER.anchor_size(rect.left_center(), label.size()).min, label, look.quiet);
        }
        let (edit, space) = (To::Edit.title(ui), To::Space.title(ui));
        if let Some(to) = kit::segments(ui, self.to, &[(To::Edit, edit.as_str(), ""), (To::Space, space.as_str(), "")]) {
            self.to = to;
        }
        let mut print = false;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            print = print_button(ui, words.print.as_str());
            if room > 500.0 {
                kit::size_slider(ui, words.size.as_str(), &mut self.zoom, ZOOM, if room < 720.0 { 72.0 } else { 120.0 });
            }
        });
        if std::mem::take(&mut self.prints) || print {
            self.print(ui, cx);
        }
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        self.wish = self.wish.saturating_sub(1);
        if let Some(by) = pan::pinch(ui, canvas.rect) {
            self.zoom = (self.zoom * by).clamp(*ZOOM.start(), *ZOOM.end());
        }
        self.paper(ui, canvas, cx);
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.pane(ui, cx);
    }

    fn keys(&self, ui: &Ui, _: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<ProofWords>();
        let mut keys = vec![Hint::new(words.key_click.as_str(), words.key_open.as_str().replace("{place}", &self.to.title(ui)))];
        if self.page != Page::Letters {
            keys.push(Hint::new("T", words.key_type.as_str()));
        }
        keys.push(Hint::new("↑ ↓", words.key_page.as_str()));
        keys.push(Hint::new(kit::controls::shortcut(ui.ctx(), "Ctrl P"), words.key_print.as_str()));
        keys
    }

    fn key(&mut self, _: &Ui, press: Press, _: &mut PlaceCx<'_>) -> bool {
        if press.mods.any() {
            return false;
        }
        match press.key {
            Key::T if self.page != Page::Letters => self.wish = WISH,
            Key::ArrowUp => self.next_page(-1),
            Key::ArrowDown => self.next_page(1),
            _ => return false,
        }
        true
    }

    fn print_page(&mut self) -> bool {
        self.prints = true;
        true
    }

    fn view(&mut self, what: Move, _: &mut PlaceCx<'_>) -> bool {
        self.zoom = what.factor().map_or(1.0, |by| (self.zoom * by).clamp(*ZOOM.start(), *ZOOM.end()));
        true
    }

    fn settle(&mut self) {
        self.kept.settle();
    }

    fn save(&self) -> Value {
        json!({
            "page": self.page.id(),
            "size": self.zoom,
            "turned": self.turned,
            "every": self.every,
            "black": self.colors.black,
            "leadsTo": self.to.id(),
            "words": self.words.choice(),
            "features": self.features,
        })
    }

    fn restore(&mut self, state: &Value) {
        let flag = |name: &str| state.get(name).and_then(Value::as_bool);
        if let Some(page) = state.get("page").and_then(Value::as_str).and_then(Page::of) {
            self.page = page;
        }
        if let Some(list) = state.get("words").and_then(Value::as_str) {
            self.words.choose(list);
        }
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.zoom = (size as f32).clamp(*ZOOM.start(), *ZOOM.end());
        }
        self.turned = flag("turned").unwrap_or(self.turned);
        self.every = flag("every").unwrap_or(self.every);
        self.colors.black = flag("black").unwrap_or(self.colors.black);
        if let Some(to) = [To::Edit, To::Space].into_iter().find(|to| state.get("leadsTo").and_then(Value::as_str) == Some(to.id())) {
            self.to = to;
        }
        if let Some(features) = state.get("features").and_then(Value::as_object) {
            let read = features.iter().filter(|(tag, _)| tag.len() == 4 && tag.is_ascii()).filter_map(|(tag, on)| Some((tag.clone(), on.as_bool()?)));
            self.features = read.take(MAX_SWITCHED).collect();
        }
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        let own: serde_json::Map<String, Value> = self.own.iter().map(|(p, t)| (p.id().to_string(), json!(t))).collect();
        vec![("proof.texts", Value::Object(own))]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if let Some(own) = value.as_object().filter(|_| part == "proof.texts") {
            let read = own.iter().filter_map(|(id, text)| Some((Page::of(id)?, text.as_str()?.chars().take(texts::MAX_TEXT).collect::<String>())));
            self.own = read.collect();
        }
    }

    /// The row of weights shows two letters of the text's size and weight, not the one held in another place: A and a, or
    /// the first ones that are drawn.
    fn weight_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        let doc = &cx.view.doc;
        let drawn = self.made.as_ref().map(|made| &made.words.letters);
        let there = |c: &char| drawn.is_none_or(|drawn| drawn.contains(c));
        let two: Vec<Arc<str>> = ['A', 'a'].into_iter().filter(there).filter_map(|c| doc.letter(c)).cloned().collect();
        if !two.is_empty() {
            return two;
        }
        let first = |kind: Kind| {
            let mut entries = doc.order.entries.iter().filter(|e| e.kind == kind);
            entries.find(|e| e.code.and_then(char::from_u32).is_some_and(|c| there(&c))).map(|e| Arc::clone(&e.name))
        };
        let two: Vec<Arc<str>> = [Kind::Upper, Kind::Lower].into_iter().filter_map(first).collect();
        let one = || first(Kind::Letter).unwrap_or_else(|| Arc::clone(&cx.focus.glyph));
        if two.is_empty() { vec![one()] } else { two }
    }

    fn returns(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests;
