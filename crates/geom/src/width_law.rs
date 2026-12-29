//! How the width of a stroke changes between two places where it is stated: the two sides and the
//! angle of the line across the path, eased by a rate at each of the two places.

/// Least and most rate. At [`MIN_RATE`] the width keeps the other place's value and jumps next to
/// this one; at [`MAX_RATE`] it swells smoothly.
pub const MIN_RATE: f64 = -1.0;
pub const MAX_RATE: f64 = 1.0;
/// How far the handles of a smooth change reach, as a share of the way.
const REACH: f64 = 0.4;
/// The least share of the smooth handle a rate keeps, so that no edge is vertical.
const LEAST_SHARE: f64 = 0.02;

/// What a stroke has at one place.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Station {
    /// The distances to the left and the right edge, looking along the path.
    pub sides: [f64; 2],
    /// Degrees, counter-clockwise, by which the line across the path is turned.
    pub angle: f64,
}

/// The change from one stated place to the next, over one segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub from: Station,
    pub to: Station,
    /// The rate after `from` and the rate before `to`.
    pub rates: [f64; 2],
    /// The shares of the way from `from` to `to` at the start and the end of the segment.
    pub u: [f64; 2],
}

impl Span {
    /// What the stroke has at `t` of the segment, from 0 to 1.
    pub fn at(&self, t: f64) -> Station {
        let [a, b] = self.u;
        let share = eased(a + (b - a) * t, self.rates);
        let mix = |x: f64, y: f64| x + (y - x) * share;
        let ([l0, r0], [l1, r1]) = (self.from.sides, self.to.sides);
        Station { sides: [mix(l0, l1), mix(r0, r1)], angle: mix(self.from.angle, self.to.angle) }
    }

    /// The same all along, with the line across the path not turned: a stroke without this span.
    pub fn is_plain(&self) -> bool {
        self.from == self.to && self.from.angle == 0.0
    }

    /// The part of the segment from `a` to `b` of its parameter, as a span of its own.
    pub fn part(&self, a: f64, b: f64) -> Self {
        let [u0, u1] = self.u;
        let at = |t: f64| u0 + (u1 - u0) * t;
        Self { u: [at(a), at(b)], ..*self }
    }
}

/// The share of the change that is done at the share `u` of the way, for the rates at its two ends.
pub fn eased(u: f64, rates: [f64; 2]) -> f64 {
    let u = if u.is_finite() { u.clamp(0.0, 1.0) } else { 0.0 };
    if u <= 0.0 || u >= 1.0 {
        return u;
    }
    let smooth = |rate: f64| {
        let rate = if rate.is_finite() { rate.clamp(MIN_RATE, MAX_RATE) } else { MAX_RATE };
        ((rate - MIN_RATE) / (MAX_RATE - MIN_RATE)).max(LEAST_SHARE)
    };
    let (first, second) = (smooth(rates[0]), smooth(rates[1]));
    // A cubic from (0, 0) to (1, 1); its handles go from flat towards the jump as the rate falls.
    let p1 = (first * REACH, 1.0 - first);
    let p2 = (1.0 - second * REACH, second);
    let cubic = |a: f64, b: f64, t: f64| {
        let s = 1.0 - t;
        3.0 * s * s * t * a + 3.0 * s * t * t * b + t * t * t
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (low + high) / 2.0;
        if cubic(p1.0, p2.0, mid) < u {
            low = mid;
        } else {
            high = mid;
        }
    }
    cubic(p1.1, p2.1, (low + high) / 2.0)
}
