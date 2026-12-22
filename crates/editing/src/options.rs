//! The view switches the pointer tools read that a window keeps in its view state: a headless session carries them as
//! options (`edit.selection` takes `options`, `docs/control-protocol.md`).

use glyphcraft_geom::Point;
use glyphcraft_tools::ToolSettings;
use glyphcraft_tools::suggestions::Switches;
use glyphcraft_tools::tt_instructor::TtDirection;
use serde_json::{Value, json};

/// The switches of a [`ToolSession`](crate::ToolSession).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// Lock Outline (`view.lockOutline`): the tools' outline edits are dropped and the report says why.
    pub lock_outline: bool,
    /// Tunni lines show (`view.showTunniLines`), so their lines and points can be dragged.
    pub tunni_lines: bool,
    /// The selection's bounding box and its knobs show (`view.showBoundingBox`).
    pub bounding_box: bool,
    /// The reference point of the Rotate and Scale tools (`transform.setOrigin`), in font units.
    pub reference: Option<Point>,
    /// The TrueType Instructor's direction (`hint.tt.toggleDirection`).
    pub tt_direction: TtDirection,
    /// Show Hints (`view.showHints`): the scene carries the PostScript hint marks, so the Select tool can pick and drag
    /// them.
    pub show_hints: bool,
    /// The axis tag the Higher-Order Interpolation tool works along; `None`, or a tag the font has no axis of: the first
    /// axis.
    pub hoi_axis: Option<String>,
    /// The snapping suggestions that are on (`view.suggestHandles`, `view.suggestLines`, `view.suggestDistance`,
    /// `view.suggestStems`); all off at the start.
    pub suggest: Switches,
    /// View › Show Image is off (`view.showImage`; on at the start, as in the window): a placed image takes presses
    /// only on a side with no paths and no components.
    pub hide_image: bool,
    /// View › Show Master Compatibility (`view.showMasterCompatibility`, off at the start): the line ends of the other
    /// layers can be dragged onto each other to swap shapes.
    pub master_compatibility: bool,
    /// Arrow keys slide the one selected node along its outline (`path.slideNode`; off at the start).
    pub slide: bool,
}

impl Options {
    /// Takes the switches `value` names (`lockOutline`, `tunniLines`, `boundingBox`: true or false; `reference`: `[x, y]`
    /// or null; `ttDirection`: `vertical` or `horizontal`; `showHints`, `slide`: true or false; `hoiAxis`: an axis tag or null) and leaves the others. Nothing changes when one is invalid.
    pub fn set_from(&mut self, value: &Value) -> Result<(), String> {
        let Some(object) = value.as_object() else { return Err("`options` must be an object".into()) };
        const KNOWN: [&str; 11] = [
            "lockOutline",
            "tunniLines",
            "boundingBox",
            "reference",
            "ttDirection",
            "showHints",
            "hoiAxis",
            "suggest",
            "showImage",
            "masterCompatibility",
            "slide",
        ];
        if let Some(key) = object.keys().find(|k| !KNOWN.contains(&k.as_str())) {
            return Err(format!("`options.{key}` is not an option; the options are {}", KNOWN.join(", ")));
        }
        let mut next = self.clone();
        let flag = |key: &str, slot: &mut bool| match object.get(key) {
            None => Ok(()),
            Some(Value::Bool(b)) => {
                *slot = *b;
                Ok(())
            }
            Some(_) => Err(format!("`options.{key}` must be true or false")),
        };
        flag("lockOutline", &mut next.lock_outline)?;
        flag("tunniLines", &mut next.tunni_lines)?;
        flag("boundingBox", &mut next.bounding_box)?;
        flag("showHints", &mut next.show_hints)?;
        flag("masterCompatibility", &mut next.master_compatibility)?;
        flag("slide", &mut next.slide)?;
        let mut show_image = !next.hide_image;
        flag("showImage", &mut show_image)?;
        next.hide_image = !show_image;
        match object.get("reference") {
            None => {}
            Some(Value::Null) => next.reference = None,
            Some(Value::Array(xy)) => {
                let numbers: Vec<f64> = xy.iter().filter_map(Value::as_f64).filter(|v| v.is_finite()).collect();
                let [x, y] = numbers[..] else { return Err("`options.reference` must be [x, y] in font units, or null".into()) };
                if numbers.len() != xy.len() {
                    return Err("`options.reference` must be [x, y] in font units, or null".into());
                }
                next.reference = Some(Point::new(x, y));
            }
            Some(_) => return Err("`options.reference` must be [x, y] in font units, or null".into()),
        }
        match object.get("ttDirection") {
            None => {}
            Some(Value::String(name)) => {
                next.tt_direction = TtDirection::parse(name).ok_or("`options.ttDirection` must be vertical or horizontal")?;
            }
            Some(_) => return Err("`options.ttDirection` must be vertical or horizontal".into()),
        }
        match object.get("hoiAxis") {
            None => {}
            Some(Value::Null) => next.hoi_axis = None,
            Some(Value::String(tag)) => next.hoi_axis = Some(tag.clone()),
            Some(_) => return Err("`options.hoiAxis` must be an axis tag or null".into()),
        }
        match object.get("suggest") {
            None => {}
            Some(Value::Object(switches)) => {
                const SWITCHES: [&str; 4] = ["handles", "lines", "distance", "stems"];
                if let Some(key) = switches.keys().find(|k| !SWITCHES.contains(&k.as_str())) {
                    return Err(format!("`options.suggest.{key}` is not a suggestion; they are {}", SWITCHES.join(", ")));
                }
                let mut on = next.suggest;
                for (key, slot) in [("handles", &mut on.handles), ("lines", &mut on.lines), ("distance", &mut on.distance), ("stems", &mut on.stems)]
                {
                    match switches.get(key) {
                        None => {}
                        Some(Value::Bool(b)) => *slot = *b,
                        Some(_) => return Err(format!("`options.suggest.{key}` must be true or false")),
                    }
                }
                next.suggest = on;
            }
            Some(_) => return Err("`options.suggest` must be an object of true/false switches".into()),
        }
        *self = next;
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "lockOutline": self.lock_outline,
            "tunniLines": self.tunni_lines,
            "boundingBox": self.bounding_box,
            "reference": self.reference.map(|p| [p.x, p.y]),
            "ttDirection": self.tt_direction.as_str(),
            "showHints": self.show_hints,
            "hoiAxis": self.hoi_axis,
            "suggest": {"handles": self.suggest.handles, "lines": self.suggest.lines, "distance": self.suggest.distance, "stems": self.suggest.stems},
            "showImage": !self.hide_image,
            "masterCompatibility": self.master_compatibility,
            "slide": self.slide,
        })
    }

    /// `settings` with the switches the tools read.
    pub fn apply_to(&self, settings: &mut ToolSettings) {
        settings.bounding_box = self.bounding_box;
        settings.reference = self.reference;
        settings.tunni_lines = self.tunni_lines;
        settings.tt_direction = self.tt_direction;
        settings.slide = self.slide;
    }
}
