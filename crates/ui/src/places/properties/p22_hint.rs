//! A hint (card P22, [`Thing::Hint`](super::Thing::Hint)): a PostScript hint, or the TrueType instructions while their tool
//! is on.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_model::Layer;
use serde_json::{Value, json};

use super::hand::Hand;
use super::p01_master::{StemWords, stem_name};
use super::{Of, p01_master};
use crate::app::models::hint_canvas::{Choice as Reference, PsHintBox, PsHintKind, ROUNDINGS, TtBox};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::canvas::hinting::{MAX_PPM, MIN_PPM, RenderingIntent};
use crate::dialogs::tt::deltas::{self, Outcome};
use crate::places::PlaceCx;
use crate::places::kit::panel::{Choice, HeadIcon, Kind, List, Number, Row, Section, Segment, Turn, follow, list, row, segments, what};
use crate::places::kit::{Icon, number};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of a hint.
    pub struct HintWords {
        hint: "glyphcraftHintForm.hint" = "Hint";
        hints: "glyphcraftHintForm.hints" = "Hints";
        delete: "glyphcraftHintForm.delete" = "Delete Hint";
        direction: "glyphcraftHintForm.direction" = "Direction";
        horizontal: "glyphcraftHintForm.horizontal" = "Horizontal stem";
        vertical: "glyphcraftHintForm.vertical" = "Vertical stem";
        ghost: "glyphcraftHintForm.ghost" = "Ghost hint";
        origin: "glyphcraftHintForm.origin" = "Origin";
        stem: "glyphcraftHintForm.stem" = "Stem";
        /// The edge a ghost hint marks.
        edge: "glyphcraftHintForm.edge" = "Edge";
        top: "glyphcraftHintForm.top" = "Top";
        bottom: "glyphcraftHintForm.bottom" = "Bottom";
        /// The step in the history.
        change: "glyphcraftHintForm.change" = "Change Hint";
        /// TrueType instructions.
        instructions: "glyphcraftHintForm.instructions" = "Instructions";
        pixels: "glyphcraftHintForm.pixels" = "Pixel size";
        across: "glyphcraftHintForm.across" = "Horizontal";
        upright: "glyphcraftHintForm.upright" = "Vertical";
        rendering: "glyphcraftHintForm.rendering" = "Rendering";
        grayscale: "glyphcraftHintForm.grayscale" = "Grayscale";
        cleartype: "glyphcraftHintForm.cleartype" = "GDI ClearType";
        directwrite: "glyphcraftHintForm.directwrite" = "DirectWrite";
        zone: "glyphcraftHintForm.zone" = "Zone";
        automatic: "glyphcraftHintForm.automatic" = "Automatic";
        no_zone: "glyphcraftHintForm.noZone" = "No zone";
        no_stem: "glyphcraftHintForm.noStem" = "No stem";
        rounding: "glyphcraftHintForm.rounding" = "Rounding";
        round: "glyphcraftHintForm.round" = "Nearest";
        up: "glyphcraftHintForm.up" = "Up";
        down: "glyphcraftHintForm.down" = "Down";
        no_rounding: "glyphcraftHintForm.noRounding" = "None";
        gdi: "glyphcraftHintForm.gdi" = "GDI ClearType only";
        deltas: "glyphcraftHintForm.deltas" = "Deltas";
    }
}

/// The stem a ghost hint becomes in a font that has none of that direction, in font units.
const STEM: f64 = 50.0;
/// The largest stem.
const LARGEST: f64 = 10_000.0;

/// What a hint marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marks {
    Horizontal,
    Vertical,
    Ghost,
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<HintWords>();
        let words: &HintWords = &words;
        let info = &cx.old_window().models.palette.info_box;
        let (tt, hint) = (info.tt.clone(), info.ps_hint.clone());
        if let Some(b) = &tt {
            instructions(ui, cx, b, words);
            return;
        }
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        let chosen: Vec<usize> = hand.selection.hints.iter().copied().collect();
        let marks = hint.as_ref().map(|hint| match hint.kind {
            PsHintKind::Horizontal => Marks::Horizontal,
            PsHintKind::Vertical => Marks::Vertical,
            PsHintKind::GhostTop | PsHintKind::GhostBottom => Marks::Ghost,
        });
        let icon = match marks {
            Some(Marks::Vertical) => Icon::HintH,
            Some(Marks::Ghost) => Icon::HintGhost,
            _ => Icon::HintV,
        };
        let title = if chosen.len() > 1 { &words.hints } else { &words.hint };
        let delete = HeadIcon::new("delete", Icon::Trash, words.delete.as_str()).key("Delete");
        if what(ui, Kind::Icon(icon), title.as_str(), "PostScript", vec![delete]).is_some() {
            cx.run("hint.ps.deleteHints", address(&hand.glyph, &hand.layer_id, json!({ "hints": chosen })));
        }
        if let Some((hint, marks)) = hint.as_ref().zip(marks) {
            Section::bare(ui, "hint.values", |ui| values(ui, cx, &hand, hint, marks, words));
        }
        let stems = Env::of(ui).words::<StemWords>();
        let master = hand.layer().map(|layer| layer.master.clone()).unwrap_or_default();
        // The stems are those of the master: a drawing between masters, a version or a color layer changes none.
        let of_master = hand.layer().is_some_and(Layer::is_master_layer);
        let refresh = HeadIcon::new("refresh", Icon::Refresh, stems.recalculate.as_str()).off(!of_master);
        let font = hand.font();
        let pressed = Section::new("hint.stems", stems.stems.as_str()).icon(refresh).show(ui, cx, |ui, _| {
            let master = font.master(&master).ok();
            list(ui, |ui| {
                for (nth, def) in font.stems.iter().enumerate() {
                    let width = number(master.and_then(|m| m.stem_values.on(def.id)).copied().unwrap_or_default());
                    let _ = Row::new(("stem", nth), stem_name(def, &stems)).quiet(&width).show(ui);
                }
            });
        });
        if pressed.is_some() {
            cx.edit(p01_master::recalculate_stems(&master));
        }
    }
}

/// `extra` with the address of a layer. The commands of hints know no background.
fn address(glyph: &str, layer: &str, extra: Value) -> Value {
    let mut params = extra;
    if let Some(params) = params.as_object_mut() {
        params.insert("glyph".into(), json!(glyph));
        params.insert("layer".into(), json!(layer));
    }
    params
}

/// Of several hints the values are those of the first one.
fn values(ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, hint: &PsHintBox, marks: Marks, words: &HintWords) {
    let at = |extra: Value| address(&hint.glyph, &hint.layer, extra);
    let set = |key: &str, v: f64| CommandRef::with_params("hint.ps.setHintValues", at(json!({ "hint": hint.index, key: v })));
    let room = row(ui, words.direction.as_str());
    // A hint keeps its direction: horizontal ones become ghosts and come back.
    let kinds = [
        Segment::icon(Marks::Horizontal, Icon::HintV, words.horizontal.as_str()).off(marks == Marks::Vertical),
        Segment::icon(Marks::Vertical, Icon::HintH, words.vertical.as_str()).off(marks != Marks::Vertical),
        Segment::icon(Marks::Ghost, Icon::HintGhost, words.ghost.as_str()).off(marks == Marks::Vertical),
    ];
    match segments(ui, room, Some(marks), &kinds) {
        Some(Marks::Ghost) => cx.run("hint.ps.makeGhostHint", at(json!({ "hints": [hint.index] }))),
        Some(Marks::Horizontal) => {
            let font = hand.font();
            let master = hand.layer().and_then(|layer| font.master(&layer.master).ok());
            let mut stems = master.into_iter().flat_map(|m| font.stems.with(&m.stem_values)).filter(|(def, width)| def.horizontal && **width > 0.0);
            let stem = stems.next().map_or(STEM, |(_, width)| *width);
            cx.edit(set("size", stem));
        }
        _ => {}
    }
    if marks == Marks::Ghost {
        let room = row(ui, words.edge.as_str());
        let edges = [Segment::icon("top", Icon::AlignTop, words.top.as_str()), Segment::icon("bottom", Icon::AlignBottom, words.bottom.as_str())];
        let now = if hint.kind == PsHintKind::GhostTop { "top" } else { "bottom" };
        if let Some(edge) = segments(ui, room, Some(now), &edges) {
            cx.run("hint.ps.setGhostDirection", at(json!({ "hints": [hint.index], "direction": edge })));
        }
    }
    let room = row(ui, words.origin.as_str());
    if let Some(turn) = Number::new(words.origin.as_str(), hint.origin).show(ui, room) {
        follow(cx, HintWords::english().change.as_str(), turn, |v| set("origin", v));
    }
    let room = row(ui, words.stem.as_str());
    let field = Number::new(words.stem.as_str(), hint.size).range(-LARGEST..=LARGEST).off(marks == Marks::Ghost);
    if let Some(turn) = field.show(ui, room) {
        follow(cx, HintWords::english().change.as_str(), turn, |v| set("size", v));
    }
    let t = Tongue::of(ui);
    for (nth, warning) in hint.warnings.iter().enumerate() {
        let _ = Row::new(("warning", nth), &plain_text::refusal(&t, warning, None)).icon(Icon::Warning).show(ui);
    }
}

/// The instructions that are selected, and how they are shown.
fn instructions(ui: &mut Ui, cx: &mut PlaceCx<'_>, b: &TtBox, words: &HintWords) {
    let on = |list: &[usize], key: &str, value: Value| address(&b.glyph, &b.layer, json!({ "instructions": list, key: value }));
    let _ = what(ui, Kind::Icon(Icon::Hint), words.instructions.as_str(), "TrueType", Vec::new());
    Section::bare(ui, "hint.instructions", |ui| {
        let room = row(ui, words.pixels.as_str());
        let field = Number::new(words.pixels.as_str(), Some(f64::from(b.ppm))).range(f64::from(MIN_PPM)..=f64::from(MAX_PPM)).decimals(0);
        // The size of the picture is no change of the font: it goes along at once.
        if let Some(Turn::To(v) | Turn::Done(v) | Turn::Put(v)) = field.show(ui, room) {
            cx.run("hint.tt.setPixelSize", json!({ "ppm": v as u16 }));
        }
        let room = row(ui, words.direction.as_str());
        let ways = [Segment::icon("vertical", Icon::HintV, words.upright.as_str()), Segment::icon("horizontal", Icon::HintH, words.across.as_str())];
        if let Some(way) = segments(ui, room, Some(if b.vertical { "vertical" } else { "horizontal" }), &ways) {
            cx.run("hint.tt.toggleDirection", json!({ "direction": way }));
        }
        let names = [&words.grayscale, &words.cleartype, &words.directwrite];
        let intents: Vec<Choice<String>> =
            RenderingIntent::ALL.iter().zip(names).map(|(intent, name)| Choice::new(intent.as_str().to_string(), name.as_str())).collect();
        let room = row(ui, words.rendering.as_str());
        let now = b.intent.as_str().to_string();
        if let Some(intent) = List::new(words.rendering.as_str(), Some(&now), &intents).show(ui, room) {
            cx.run("hint.tt.setRenderingIntent", json!({ "intent": intent }));
        }
        let references = [
            (&words.zone, &words.no_zone, &b.snaps, &b.zone, &b.zones, "hint.tt.setSnapZone", "zone"),
            (&words.stem, &words.no_stem, &b.stems, &b.stem, &b.stem_names, "hint.tt.setStemReference", "stem"),
        ];
        for (name, none, chosen, now, all, id, key) in references {
            if chosen.is_empty() {
                continue;
            }
            let mut choices = vec![Choice::new("auto".to_string(), words.automatic.as_str()), Choice::new("none".to_string(), none.as_str())];
            choices.extend(all.iter().map(|one| Choice::new(one.clone(), one.clone())));
            let now = now.as_ref().map(|now: &Reference| now.param().to_string());
            let room = row(ui, name.as_str());
            if let Some(picked) = List::new(name.as_str(), now.as_ref(), &choices).show(ui, room) {
                cx.run(id, on(chosen, key, json!(picked)));
            }
        }
        if !b.rounded.is_empty() {
            let names = [&words.round, &words.up, &words.down, &words.no_rounding, &words.gdi];
            let choices: Vec<Choice<String>> =
                ROUNDINGS.iter().zip(names).map(|((_, param), name)| Choice::new((*param).to_string(), name.as_str())).collect();
            let room = row(ui, words.rounding.as_str());
            if let Some(picked) = List::new(words.rounding.as_str(), b.rounding.as_ref(), &choices).show(ui, room) {
                cx.run("hint.tt.setRounding", on(&b.rounded, "rounding", json!(picked)));
            }
        }
    });
    if let Some(table) = &b.table {
        Section::new("hint.deltas", words.deltas.as_str()).show(ui, cx, |ui, cx| {
            let table = deltas::DeltaTable { title: words.deltas.as_str().to_string(), ..table.clone() };
            if let Some(Outcome::Click(click)) = deltas::view(ui, &table)
                && let Some(cells) = table.cells_param(&click)
            {
                cx.run("hint.tt.setDeltas", on(&b.deltas, "cells", cells));
            }
        });
    }
}
