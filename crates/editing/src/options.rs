//! The view state the pointer tools read. The on/off switches are the session's ([`glyphcraft_engine::view_state`]) until
//! a caller sets one here: `edit.selection` takes `options` (`docs/control-protocol.md`), and a switch given there stays
//! this tool session's own until it is given as null.

use glyphcraft_engine::hinting::Direction;
use glyphcraft_engine::view_state::{ToolState, ViewSwitches};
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
    /// The point placed with the Rotate or Scale tool (`transform.setOrigin`), in font units. The tools go about it while the
    /// session's origin is the reference point.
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
    /// A caller placed or removed [`Options::reference`] since the last sync: it goes to the session.
    pub(crate) placed_reference: bool,
    /// The switches a caller set.
    own: Own,
}

/// Which switches of [`Options`] a caller set, so that they don't follow the session's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Own {
    lock_outline: bool,
    tunni_lines: bool,
    bounding_box: bool,
    show_hints: bool,
    show_image: bool,
    master_compatibility: bool,
    handles: bool,
    lines: bool,
    distance: bool,
    stems: bool,
    tt_direction: bool,
    hoi_axis: bool,
}

impl Options {
    /// Takes the Instructor's direction and the interpolation axis from the session, but for those a caller set.
    pub fn follow_tools(&mut self, session: &ToolState) {
        if !self.own.tt_direction {
            self.tt_direction = match session.instructor.direction {
                Direction::Vertical => TtDirection::Vertical,
                Direction::Horizontal => TtDirection::Horizontal,
            };
        }
        if !self.placed_reference {
            self.reference = session.palette.transform.point.map(|[x, y]| Point::new(x, y));
        }
        if !self.own.hoi_axis {
            self.hoi_axis.clone_from(&session.hoi_axis);
        }
    }

    /// Takes the session's view switches, but for those a caller set.
    pub fn follow(&mut self, session: &ViewSwitches) {
        let own = self.own;
        let hide_image = !session.image;
        for (own, slot, now) in [
            (own.lock_outline, &mut self.lock_outline, session.lock_outline),
            (own.tunni_lines, &mut self.tunni_lines, session.tunni_lines),
            (own.bounding_box, &mut self.bounding_box, session.bounding_box),
            (own.show_hints, &mut self.show_hints, session.hints),
            (own.show_image, &mut self.hide_image, hide_image),
            (own.master_compatibility, &mut self.master_compatibility, session.master_compatibility),
            (own.handles, &mut self.suggest.handles, session.suggest_handles),
            (own.lines, &mut self.suggest.lines, session.suggest_lines),
            (own.distance, &mut self.suggest.distance, session.suggest_distance),
            (own.stems, &mut self.suggest.stems, session.suggest_stems),
        ] {
            if !own {
                *slot = now;
            }
        }
    }

    /// Takes the switches `value` names (`lockOutline`, `tunniLines`, `boundingBox`: true or false; `reference`: `[x, y]`
    /// or null; `ttDirection`: `vertical` or `horizontal`; `showHints`, `slide`: true or false; `hoiAxis`: an axis tag or null) and leaves the others. A switch given
    /// as null follows the session's again ([`Options::follow`]). Nothing changes when one is invalid.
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
        let flag = |key: &str, slot: &mut bool, own: &mut bool| match object.get(key) {
            None => Ok(()),
            Some(Value::Null) => {
                *own = false;
                Ok(())
            }
            Some(Value::Bool(b)) => {
                (*slot, *own) = (*b, true);
                Ok(())
            }
            Some(_) => Err(format!("`options.{key}` must be true or false, or null to follow the session")),
        };
        flag("lockOutline", &mut next.lock_outline, &mut next.own.lock_outline)?;
        flag("tunniLines", &mut next.tunni_lines, &mut next.own.tunni_lines)?;
        flag("boundingBox", &mut next.bounding_box, &mut next.own.bounding_box)?;
        flag("showHints", &mut next.show_hints, &mut next.own.show_hints)?;
        flag("masterCompatibility", &mut next.master_compatibility, &mut next.own.master_compatibility)?;
        let mut show_image = !next.hide_image;
        flag("showImage", &mut show_image, &mut next.own.show_image)?;
        next.hide_image = !show_image;
        match object.get("slide") {
            None => {}
            Some(Value::Bool(on)) => next.slide = *on,
            Some(_) => return Err("`options.slide` must be true or false".into()),
        }
        next.placed_reference |= object.contains_key("reference");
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
            Some(Value::Null) => next.own.tt_direction = false,
            Some(Value::String(name)) => {
                next.tt_direction = TtDirection::parse(name).ok_or("`options.ttDirection` must be vertical or horizontal")?;
                next.own.tt_direction = true;
            }
            Some(_) => return Err("`options.ttDirection` must be vertical or horizontal".into()),
        }
        match object.get("hoiAxis") {
            None => {}
            Some(Value::Null) => next.own.hoi_axis = false,
            Some(Value::String(tag)) => (next.hoi_axis, next.own.hoi_axis) = (Some(tag.clone()), true),
            Some(_) => return Err("`options.hoiAxis` must be an axis tag or null".into()),
        }
        match object.get("suggest") {
            None => {}
            Some(Value::Object(switches)) => {
                const SWITCHES: [&str; 4] = ["handles", "lines", "distance", "stems"];
                if let Some(key) = switches.keys().find(|k| !SWITCHES.contains(&k.as_str())) {
                    return Err(format!("`options.suggest.{key}` is not a suggestion; they are {}", SWITCHES.join(", ")));
                }
                let (on, own) = (&mut next.suggest, &mut next.own);
                for (key, slot, own) in [
                    ("handles", &mut on.handles, &mut own.handles),
                    ("lines", &mut on.lines, &mut own.lines),
                    ("distance", &mut on.distance, &mut own.distance),
                    ("stems", &mut on.stems, &mut own.stems),
                ] {
                    match switches.get(key) {
                        None => {}
                        Some(Value::Null) => *own = false,
                        Some(Value::Bool(b)) => (*slot, *own) = (*b, true),
                        Some(_) => return Err(format!("`options.suggest.{key}` must be true or false, or null to follow the session")),
                    }
                }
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
        settings.tunni_lines = self.tunni_lines;
        settings.tt_direction = self.tt_direction;
        settings.slide = self.slide;
    }
}
