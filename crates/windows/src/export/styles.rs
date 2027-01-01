//! The styles and the variable fonts of the family, each written in itself.

use std::collections::BTreeMap;
use std::rc::Rc;

use egui::Ui;
use glyphcraft_kit::engine::model::{Font, Instance};
use glyphcraft_kit::{Cx, Value, json};
use glyphcraft_widgets::blocks::Sample;
use glyphcraft_widgets::{Asked, sample_word};

/// Most styles that are written in themselves; the others are in the letters of the window.
const DRAWN: usize = 200;
/// Most letters `a` in the row of a variable font.
const LETTERS: usize = 8;
/// The weight class of the style a variable font is written in.
const REGULAR: f64 = 400.0;

/// A static font that can be exported.
#[derive(Clone, Debug)]
pub struct Style {
    /// Its key in [`Words`].
    pub key: String,
    /// The name of the instance as the export takes it; empty for a font without instances.
    pub name: String,
    pub full: String,
    /// The place of the instance in the font.
    pub at: Option<usize>,
}

/// A variable font that can be exported.
#[derive(Clone, Debug)]
pub struct Variable {
    pub key: String,
    /// The name of its row in Exports; empty for the one a font has without a row.
    pub name: String,
    pub stem: String,
}

pub fn key_of(instance: Option<usize>) -> String {
    instance.map_or_else(|| "style".to_owned(), |at| format!("style {at}"))
}

pub fn key_of_variable(stem: &str) -> String {
    format!("variable {stem}")
}

fn exported(font: &Font) -> impl Iterator<Item = (usize, &Instance)> {
    font.instances.iter().enumerate().filter(|(_, one)| one.exports && one.kind.as_deref() != Some("variable"))
}

/// The static fonts of `font`: its active instances that are not for the variable font only, or its first master when it has no instances at all.
pub fn styles(font: &Font) -> Vec<Style> {
    let full = |name: &str| format!("{} {name}", font.family_name).trim().to_owned();
    if !font.instances.iter().any(|one| one.kind.as_deref() != Some("variable")) {
        let master = font.masters.first().map(|master| master.name.as_str()).unwrap_or_default();
        return vec![Style { key: key_of(None), name: String::new(), full: full(master), at: None }];
    }
    let label = |at: usize, name: &str| if name.is_empty() { format!("#{at}") } else { name.to_owned() };
    exported(font)
        .filter(|(_, one)| one.makes_static_font())
        .map(|(at, one)| Style { key: key_of(Some(at)), name: label(at, &one.name), full: full(&label(at, &one.name)), at: Some(at) })
        .collect()
}

/// The variable fonts in the answer of `font.instance.variableFontSettings`, without those that are switched off in Font Info.
pub fn variables(answer: &Value) -> Vec<Variable> {
    let word = |one: &Value, key: &str| one.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let named = |one: &Value| if one.get("instance").is_some_and(Value::is_number) { word(one, "name") } else { String::new() };
    let all = answer.get("settings").and_then(Value::as_array).into_iter().flatten();
    all.filter(|one| one.get("active").and_then(Value::as_bool) != Some(false))
        .map(|one| {
            let stem = word(one, "stem");
            Variable { key: key_of_variable(&stem), name: named(one), stem }
        })
        .collect()
}

fn location(font: &Font, instance: &Instance) -> Value {
    json!(font.axes.iter().map(|axis| axis.tag.as_str()).zip(instance.location.in_order(&font.axes).iter().copied()).collect::<BTreeMap<&str, f64>>())
}

/// The style a variable font is written in: the one of the regular weight, else the one in the middle.
fn regular(font: &Font) -> Option<&Instance> {
    use glyphcraft_kit::engine::model::StyleClass;
    let all: Vec<&Instance> = exported(font).map(|(_, one)| one).collect();
    let weight = |one: &&&Instance| match &one.weight_class {
        None => true,
        Some(StyleClass::Number(weight)) => *weight == REGULAR,
        Some(StyleClass::Name(name)) => name == "Regular" || name == "Normal",
    };
    all.iter().find(weight).or_else(|| all.get(all.len() / 2)).copied()
}

/// A name in the outlines of a style, and one letter of it.
#[derive(Default)]
struct Word {
    asked: Asked,
    /// The state of the font and the name the glyphs were looked up for.
    of: Option<(u64, String)>,
    names: Vec<String>,
    letter: Option<String>,
    from: Option<Rc<Value>>,
    word: Option<Sample>,
    sign: Option<Sample>,
}

impl Word {
    /// Looks up the glyphs of `text`; none when the font lacks one of its letters.
    fn look_up(&mut self, font: &Font, revision: u64, text: &str) {
        if self.of.as_ref().is_some_and(|(at, of)| *at == revision && of == text) {
            return;
        }
        let glyph = |letter: char| font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&u32::from(letter))).map(|glyph| glyph.name.to_string());
        self.of = Some((revision, text.to_owned()));
        self.names = text.chars().map(glyph).collect::<Option<Vec<String>>>().unwrap_or_default();
        self.letter = glyph('a').or_else(|| sample_word::names(font).into_iter().next());
        self.from = None;
    }

    fn ask(&mut self, ui: &Ui, cx: &Cx<'_>, font: &Font, at: Option<Value>) {
        let mut glyphs = self.names.clone();
        glyphs.extend(self.letter.clone());
        glyphs.sort();
        glyphs.dedup();
        if glyphs.is_empty() {
            (self.word, self.sign) = (None, None);
            return;
        }
        let mut params = json!({ "glyphs": glyphs });
        if let (Some(at), Some(params)) = (at, params.as_object_mut()) {
            params.insert("location".to_owned(), at);
        }
        let Some(answer) = self.asked.get(ui, cx, "font.glyphOutlines", &params) else { return };
        if self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let read = |names: &[String]| Some(sample_word::read(names, font.units_per_em, &answer)).filter(|word| !word.letters.is_empty());
        // A name with a letter that can't be drawn in this style would lack it.
        let drawn = |(name, (_, path)): (&String, &(f64, std::sync::Arc<_>))| name == "space" || !kurbo::BezPath::elements(path).is_empty();
        self.word = read(&self.names).filter(|word| word.letters.len() == self.names.len() && self.names.iter().zip(&word.letters).all(drawn));
        self.sign = self.letter.as_ref().and_then(|letter| read(std::slice::from_ref(letter)));
        self.from = Some(answer.value);
    }
}

#[derive(Default)]
pub struct Words(BTreeMap<String, Word>);

impl Words {
    pub fn ask(&mut self, ui: &Ui, cx: &Cx<'_>, styles: &[Style], variable: &[Variable]) {
        let Some(doc) = cx.doc() else { return };
        let font = &*doc.font;
        for style in styles.iter().take(DRAWN) {
            let instance = style.key.strip_prefix("style ").and_then(|at| at.parse::<usize>().ok()).and_then(|at| font.instances.get(at));
            let own = self.0.entry(style.key.clone()).or_default();
            own.look_up(font, doc.revision, &style.full);
            own.ask(ui, cx, font, instance.map(|one| location(font, one)));
        }
        for one in variable.iter().take(DRAWN) {
            let own = self.0.entry(one.key.clone()).or_default();
            own.look_up(font, doc.revision, one.stem.rsplit('/').next().unwrap_or(&one.stem));
            own.ask(ui, cx, font, regular(font).map(|one| location(font, one)));
        }
    }

    pub fn word(&self, key: &str) -> Option<&Sample> {
        self.0.get(key)?.word.as_ref()
    }

    /// The letter `a` in some of the styles, from the first to the last.
    pub fn letters(&self, styles: &[Style]) -> Vec<Sample> {
        let count = styles.len().min(LETTERS);
        let last = styles.len().saturating_sub(1);
        let at = |step: usize| (step * last).checked_div(count.saturating_sub(1)).unwrap_or(0);
        (0..count).filter_map(|step| self.0.get(&styles.get(at(step))?.key)?.sign.clone()).collect()
    }
}
