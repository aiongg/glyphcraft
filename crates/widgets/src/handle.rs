//! A selected handle as its fields say it: how far it is from its node, sideways and up, how long it is and where it
//! points. A typed number moves the handle; its node stays.

use glyphcraft_kit::Value;

/// One selected handle, from an answer of `selection.describe`.
#[derive(Clone, Copy)]
pub struct Handle {
    /// Where its node is.
    node: [f64; 2],
    pub dx: f64,
    pub dy: f64,
}

impl Handle {
    /// `None` unless the selection is one handle.
    pub fn of(selection: &Value) -> Option<Handle> {
        let read = |key: &str| selection.get(key).and_then(Value::as_f64);
        if selection.get("kind").and_then(Value::as_str) != Some("handle") {
            return None;
        }
        let (dx, dy) = (read("dx")?, read("dy")?);
        Some(Handle { node: [read("x")? - dx, read("y")? - dy], dx, dy })
    }

    pub fn length(self) -> f64 {
        self.dx.hypot(self.dy)
    }

    /// Degrees counterclockwise from level, from −180 to 180. A handle on its node points nowhere.
    pub fn angle(self) -> Option<f64> {
        (self.length() > 0.0).then(|| self.dy.atan2(self.dx).to_degrees())
    }

    /// The handle's place with another distance from the node, sideways or up.
    pub fn moved(self, dx: f64, dy: f64) -> [f64; 2] {
        let [x, y] = self.node;
        [x + dx, y + dy]
    }

    /// The handle's place `length` from the node in the direction it has; `None` when it has none.
    pub fn with_length(self, length: f64) -> Option<[f64; 2]> {
        let now = self.length();
        (now > 0.0).then(|| self.moved(self.dx * length / now, self.dy * length / now))
    }

    /// The handle's place turned to `degrees`, as long as it is.
    pub fn with_angle(self, degrees: f64) -> [f64; 2] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        self.moved(self.length() * cos, self.length() * sin)
    }
}
