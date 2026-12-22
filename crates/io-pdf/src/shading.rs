//! Axial and radial shadings (types 2 and 3) with exponential and stitching functions (types 2
//! and 3), as `sh` paints them. A shading is read once into a table of [`RAMP_LEN`] colours
//! along its parameter, so painting a pixel is a lookup.
//!
//! Left undrawn: function-based, mesh and pattern shadings, sampled and PostScript functions,
//! and `Separation`, `DeviceN` and `Lab` spaces.

use lopdf::{Dictionary, Document, Object};

use crate::content::Pt;
use crate::image::{Space, space_of};
use crate::load::{deref, dict, number};

/// Colours kept along a shading's parameter range.
pub(crate) const RAMP_LEN: usize = 256;
/// Deepest nesting of stitching functions.
const MAX_FUNCTION_DEPTH: usize = 4;
/// Most functions read for one shading.
const MAX_FUNCTIONS: usize = 128;
/// Most numbers read from one function array.
const MAX_ARRAY: usize = 64;

#[derive(Clone, Debug)]
pub(crate) enum Geometry {
    Axial { p0: Pt, p1: Pt },
    Radial { c0: Pt, r0: f64, c1: Pt, r1: f64 },
}

#[derive(Clone, Debug)]
pub(crate) struct Shading {
    pub(crate) geometry: Geometry,
    /// Whether the colours continue past the start and past the end.
    pub(crate) extend: [bool; 2],
    pub(crate) ramp: Vec<[u8; 3]>,
}

impl Shading {
    /// The colour at `p`, a point of the shading's own space; `None` where nothing is painted.
    pub(crate) fn colour_at(&self, p: Pt) -> Option<[u8; 3]> {
        let s = match self.geometry {
            Geometry::Axial { p0, p1 } => {
                let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
                let len2 = dx * dx + dy * dy;
                if len2 <= 0.0 {
                    return None;
                }
                let s = ((p.0 - p0.0) * dx + (p.1 - p0.1) * dy) / len2;
                self.within(s)?
            }
            Geometry::Radial { c0, r0, c1, r1 } => {
                let (cdx, cdy, dr) = (c1.0 - c0.0, c1.1 - c0.1, r1 - r0);
                let (px, py) = (p.0 - c0.0, p.1 - c0.1);
                // |p - c(s)| = r(s) as a x² - 2 b x + c = 0 in s.
                let a = cdx * cdx + cdy * cdy - dr * dr;
                let b = px * cdx + py * cdy + r0 * dr;
                let c = px * px + py * py - r0 * r0;
                let valid = |s: f64| (r0 + s * dr >= 0.0).then(|| self.within(s)).flatten();
                if a.abs() < 1e-12 {
                    if b.abs() < 1e-12 {
                        return None;
                    }
                    valid(c / (2.0 * b))?
                } else {
                    let disc = b * b - a * c;
                    if disc < 0.0 {
                        return None;
                    }
                    let root = disc.sqrt();
                    let (hi, lo) = ((b + root) / a, (b - root) / a);
                    let (hi, lo) = if hi >= lo { (hi, lo) } else { (lo, hi) };
                    valid(hi).or_else(|| valid(lo))?
                }
            }
        };
        let at = (s * (RAMP_LEN - 1) as f64).round().clamp(0.0, (RAMP_LEN - 1) as f64) as usize;
        self.ramp.get(at).copied()
    }

    /// `s` itself when it is in 0 to 1 or the shading extends that way; else `None`.
    fn within(&self, s: f64) -> Option<f64> {
        if !s.is_finite() {
            return None;
        }
        if s < 0.0 {
            return self.extend[0].then_some(0.0);
        }
        if s > 1.0 {
            return self.extend[1].then_some(1.0);
        }
        Some(s)
    }
}

enum Function {
    /// Type 2: `c0 + x^n (c1 - c0)`.
    Exponential { c0: Vec<f64>, c1: Vec<f64>, n: f64, domain: [f64; 2] },
    /// Type 3: sub-functions over `bounds`, their inputs mapped by `encode`.
    Stitching { functions: Vec<Function>, bounds: Vec<f64>, encode: Vec<f64>, domain: [f64; 2] },
}

fn numbers(doc: &Document, obj: Option<&Object>) -> Option<Vec<f64>> {
    let Object::Array(items) = deref(doc, obj?).ok()? else { return None };
    if items.len() > MAX_ARRAY {
        return None;
    }
    items.iter().map(|o| number(doc, o)).collect()
}

fn domain(doc: &Document, d: &Dictionary) -> [f64; 2] {
    match numbers(doc, d.get(b"Domain").ok()).as_deref() {
        Some(&[a, b, ..]) if a.is_finite() && b.is_finite() => [a, b],
        _ => [0.0, 1.0],
    }
}

fn function(doc: &Document, obj: &Object, depth: usize, count: &mut usize) -> Option<Function> {
    *count += 1;
    if depth > MAX_FUNCTION_DEPTH || *count > MAX_FUNCTIONS {
        return None;
    }
    let d = dict(doc, obj)?;
    let kind = number(doc, d.get(b"FunctionType").ok()?)? as i64;
    let domain = domain(doc, d);
    match kind {
        2 => {
            let c0 = numbers(doc, d.get(b"C0").ok()).unwrap_or_else(|| vec![0.0]);
            let c1 = numbers(doc, d.get(b"C1").ok()).unwrap_or_else(|| vec![1.0]);
            let n = number(doc, d.get(b"N").ok()?)?;
            (c0.len() == c1.len() && !c0.is_empty()).then_some(Function::Exponential { c0, c1, n, domain })
        }
        3 => {
            let Object::Array(subs) = deref(doc, d.get(b"Functions").ok()?).ok()? else { return None };
            if subs.is_empty() || subs.len() > MAX_ARRAY {
                return None;
            }
            let functions = subs.iter().map(|f| function(doc, f, depth + 1, count)).collect::<Option<Vec<_>>>()?;
            let bounds = numbers(doc, d.get(b"Bounds").ok()).unwrap_or_default();
            let encode = numbers(doc, d.get(b"Encode").ok())?;
            (bounds.len() + 1 == functions.len() && encode.len() >= 2 * functions.len()).then_some(Function::Stitching {
                functions,
                bounds,
                encode,
                domain,
            })
        }
        _ => None,
    }
}

impl Function {
    fn eval(&self, x: f64) -> Vec<f64> {
        match self {
            Function::Exponential { c0, c1, n, domain } => {
                let x = x.clamp(domain[0].min(domain[1]), domain[0].max(domain[1]));
                let xn = if *n == 1.0 { x } else { x.powf(*n) };
                let xn = if xn.is_finite() { xn } else { 0.0 };
                c0.iter().zip(c1).map(|(a, b)| a + xn * (b - a)).collect()
            }
            Function::Stitching { functions, bounds, encode, domain } => {
                let x = x.clamp(domain[0].min(domain[1]), domain[0].max(domain[1]));
                let last = functions.len().saturating_sub(1);
                let i = bounds.iter().take_while(|b| x >= **b).count().min(last);
                let lo = if i == 0 { domain[0] } else { bounds.get(i - 1).copied().unwrap_or(domain[0]) };
                let hi = if i == last { domain[1] } else { bounds.get(i).copied().unwrap_or(domain[1]) };
                let e0 = encode.get(2 * i).copied().unwrap_or(0.0);
                let e1 = encode.get(2 * i + 1).copied().unwrap_or(1.0);
                let t = if hi == lo { e0 } else { e0 + (x - lo) * (e1 - e0) / (hi - lo) };
                functions.get(i).map(|f| f.eval(t)).unwrap_or_default()
            }
        }
    }
}

/// The shading `obj` describes, or `None` when it is of a kind not drawn or is damaged.
pub(crate) fn parse(doc: &Document, obj: &Object, resources: Option<&Dictionary>) -> Option<Shading> {
    let d = dict(doc, obj)?;
    let kind = number(doc, d.get(b"ShadingType").ok()?)? as i64;
    let space = space_of(doc, d.get(b"ColorSpace").ok()?, resources, 0)?;
    if matches!(space, Space::Indexed { .. }) {
        return None;
    }
    let coords = numbers(doc, d.get(b"Coords").ok())?;
    let geometry = match (kind, coords.as_slice()) {
        (2, &[x0, y0, x1, y1]) => Geometry::Axial { p0: (x0, y0), p1: (x1, y1) },
        (3, &[x0, y0, r0, x1, y1, r1]) if r0 >= 0.0 && r1 >= 0.0 => Geometry::Radial { c0: (x0, y0), r0, c1: (x1, y1), r1 },
        _ => return None,
    };
    let [t0, t1] = domain(doc, d);
    let extend = match d.get(b"Extend").ok().and_then(|o| deref(doc, o).ok()) {
        Some(Object::Array(items)) => {
            let flag = |i: usize| items.get(i).and_then(|o| deref(doc, o).ok()).and_then(|o| o.as_bool().ok()).unwrap_or(false);
            [flag(0), flag(1)]
        }
        _ => [false; 2],
    };

    let mut count = 0;
    let function_obj = deref(doc, d.get(b"Function").ok()?).ok()?;
    // One function with a result for each component, or one function for each component.
    let functions: Vec<Function> = match function_obj {
        Object::Array(items) => items.iter().map(|f| function(doc, f, 0, &mut count)).collect::<Option<_>>()?,
        single => vec![function(doc, single, 0, &mut count)?],
    };
    let n = space.components();
    let mut ramp = Vec::with_capacity(RAMP_LEN);
    for i in 0..RAMP_LEN {
        let t = t0 + (t1 - t0) * i as f64 / (RAMP_LEN - 1) as f64;
        let comps: Vec<f64> = if functions.len() == 1 {
            functions.first()?.eval(t)
        } else {
            functions.iter().map(|f| f.eval(t).first().copied().unwrap_or(0.0)).collect()
        };
        if comps.len() < n || comps.iter().any(|c| !c.is_finite()) {
            return None;
        }
        ramp.push(space.rgb(comps.get(..n)?));
    }
    Some(Shading { geometry, extend, ramp })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp_of(from: [u8; 3], to: [u8; 3]) -> Vec<[u8; 3]> {
        (0..RAMP_LEN)
            .map(|i| {
                let t = i as f64 / (RAMP_LEN - 1) as f64;
                [0, 1, 2].map(|c| {
                    let (a, b) = (f64::from(from.get(c).copied().unwrap_or(0)), f64::from(to.get(c).copied().unwrap_or(0)));
                    (a + t * (b - a)).round() as u8
                })
            })
            .collect()
    }

    #[test]
    fn axial_colours_follow_the_axis_and_extend_only_when_asked() {
        let ramp = ramp_of([0, 0, 0], [255, 255, 255]);
        let mut shading = Shading { geometry: Geometry::Axial { p0: (0.0, 0.0), p1: (100.0, 0.0) }, extend: [false, true], ramp };
        assert_eq!(shading.colour_at((0.0, 50.0)), Some([0, 0, 0]));
        assert_eq!(shading.colour_at((100.0, -3.0)), Some([255, 255, 255]));
        assert_eq!(shading.colour_at((-1.0, 0.0)), None);
        assert_eq!(shading.colour_at((500.0, 0.0)), Some([255, 255, 255]));
        shading.extend = [true, false];
        assert_eq!(shading.colour_at((-1.0, 0.0)), Some([0, 0, 0]));
        // A zero-length axis paints nothing.
        shading.geometry = Geometry::Axial { p0: (5.0, 5.0), p1: (5.0, 5.0) };
        assert_eq!(shading.colour_at((5.0, 5.0)), None);
    }

    #[test]
    fn radial_colours_grow_from_the_inner_circle() {
        let ramp = ramp_of([0, 0, 0], [255, 255, 255]);
        let shading = Shading { geometry: Geometry::Radial { c0: (0.0, 0.0), r0: 0.0, c1: (0.0, 0.0), r1: 100.0 }, extend: [false, false], ramp };
        assert_eq!(shading.colour_at((0.0, 0.0)), Some([0, 0, 0]));
        let mid = shading.colour_at((50.0, 0.0)).unwrap();
        assert!((127..=128).contains(&mid[0]), "{mid:?}");
        assert_eq!(shading.colour_at((100.0, 0.0)), Some([255, 255, 255]));
        assert_eq!(shading.colour_at((101.0, 0.0)), None);
    }

    #[test]
    fn stitching_switches_functions_at_its_bounds() {
        let exp = |c0: f64, c1: f64| Function::Exponential { c0: vec![c0], c1: vec![c1], n: 1.0, domain: [0.0, 1.0] };
        let f = Function::Stitching {
            functions: vec![exp(0.0, 1.0), exp(1.0, 0.0)],
            bounds: vec![0.5],
            encode: vec![0.0, 1.0, 0.0, 1.0],
            domain: [0.0, 1.0],
        };
        assert_eq!(f.eval(0.25), vec![0.5]);
        assert_eq!(f.eval(0.5), vec![1.0]);
        assert_eq!(f.eval(0.75), vec![0.5]);
        assert_eq!(f.eval(5.0), vec![0.0], "the input is clamped to the domain");
    }
}
