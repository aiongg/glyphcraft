//! Path data of SVG from outside: a file, a command, the clipboard.
//!
//! kurbo makes as many curves of an arc as its radius asks for, without a limit: a text of thirty characters can ask for more
//! memory than there is, which ends the app. [`path_from_svg`] counts the curves before it has any made.

use crate::BezPath;

/// Largest number of a path.
pub const MAX_PATH_NUMBER: f64 = 1e9;
/// Most lines and curves a path is read into.
pub const MAX_PATH_ELEMENTS: usize = 2_000_000;
/// An arc with a smaller radius is a line.
const LEAST_RADIUS: f64 = 1e-5;
/// How far the curves of an arc may be from it, in units: what kurbo and usvg read arcs with.
const TOLERANCE: f64 = 0.1;

/// The path of `text`, or why there is none. Use it, and never [`BezPath::from_svg`], for text this app didn't write.
pub fn path_from_svg(text: &str) -> Result<BezPath, String> {
    match most_elements(text) {
        None => Err(format!("a number of the path is beyond ±{MAX_PATH_NUMBER}")),
        Some(count) if count > MAX_PATH_ELEMENTS => Err(format!("the path has more than {MAX_PATH_ELEMENTS} lines and curves")),
        Some(_) => BezPath::from_svg(text).map_err(|e| e.to_string()),
    }
}

/// At most so many lines and curves come of `text`; `None` when a number is beyond [`MAX_PATH_NUMBER`].
pub fn most_elements(text: &str) -> Option<usize> {
    let mut scan = Scan { text, at: 0 };
    let mut count = 0usize;
    let mut command = 0u8;
    // No point was farther from (0, 0) than this, in x and y together.
    let mut far = 0.0f64;
    loop {
        scan.skip();
        let Some(next) = scan.byte() else { return Some(count) };
        if next.is_ascii_alphabetic() {
            (command, scan.at) = (next, scan.at + 1);
            count = count.saturating_add(1);
            continue;
        }
        let (mut sum, mut radii, mut whole) = (0.0f64, [0.0f64; 2], true);
        let arc = command.eq_ignore_ascii_case(&b'a');
        let numbers = match command.to_ascii_lowercase() {
            b'h' | b'v' => 1,
            b'm' | b'l' | b't' => 2,
            b's' | b'q' => 4,
            b'c' => 6,
            b'a' => 7,
            _ => 0,
        };
        for n in 0..numbers {
            scan.skip();
            let value = if arc && (n == 3 || n == 4) { scan.flag() } else { scan.number() };
            let Some(value) = value else {
                whole = false;
                break;
            };
            if !(value.abs() <= MAX_PATH_NUMBER) {
                return None;
            }
            match radii.get_mut(n).filter(|_| arc) {
                Some(radius) => *radius = value.abs(),
                None if arc && n < 5 => {}
                None => sum += value.abs(),
            }
        }
        if numbers == 0 || !whole {
            // No path: what comes after counts all the same.
            scan.at += 1;
            continue;
        }
        let relative = command.is_ascii_lowercase();
        if arc {
            let [x, y] = radii;
            count = count.saturating_add(pieces(x, y, if relative { sum } else { far + sum }));
        }
        far = if relative { far + sum } else { far.max(sum) };
        count = count.saturating_add(1);
    }
}

/// At most so many curves make an arc with the radii `x` and `y` between two points no farther than `apart`. Radii that are too
/// small for that are made larger, both alike.
fn pieces(x: f64, y: f64, apart: f64) -> usize {
    let (least, most) = (x.min(y), x.max(y));
    if least <= LEAST_RADIUS {
        return 1;
    }
    let radius = most * (apart / least).max(1.0);
    // A few at least, and never more than can be counted.
    (1.1163 * radius / TOLERANCE).powf(1.0 / 6.0).clamp(4.0, 1e9).ceil() as usize
}

struct Scan<'t> {
    text: &'t str,
    at: usize,
}

impl Scan<'_> {
    fn byte(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip(&mut self) {
        while self.byte().is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 12 | b',')) {
            self.at += 1;
        }
    }

    fn digits(&mut self) -> usize {
        let from = self.at;
        while self.byte().is_some_and(|b| b.is_ascii_digit()) {
            self.at += 1;
        }
        self.at - from
    }

    fn flag(&mut self) -> Option<f64> {
        let flag = self.byte().filter(|b| matches!(b, b'0' | b'1'))?;
        self.at += 1;
        Some(f64::from(flag - b'0'))
    }

    fn number(&mut self) -> Option<f64> {
        let from = self.at;
        if self.byte().is_some_and(|b| matches!(b, b'-' | b'+')) {
            self.at += 1;
        }
        let mut digits = self.digits();
        if self.byte() == Some(b'.') {
            self.at += 1;
            digits += self.digits();
        }
        if digits == 0 {
            return None;
        }
        if self.byte().is_some_and(|b| matches!(b, b'e' | b'E')) {
            let end = self.at;
            self.at += 1;
            if self.byte().is_some_and(|b| matches!(b, b'-' | b'+')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                self.at = end;
            }
        }
        self.text.get(from..self.at)?.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Red when a short text can take all the memory there is. Before the check the first of these asked for 10^12 curves.
    #[test]
    fn a_huge_arc_is_refused() {
        for text in [
            "M0 0 A1e75 1e75 0 0 1 1e75 0 Z",
            "M0 0 a1e-75 1e300 0 0 1 9 0",
            "M0 0A1 1 0 011e75 0",
            "M0 0 1e9 1e9 L1e999 0",
            "m0 0 a1e-4 1e9 0 01 1e9 1e9 a1e-4 1e9 0 01 1e9 1e9",
        ] {
            let count = most_elements(text);
            assert!(count.is_none_or(|count| count < 100_000), "{text}: {count:?}");
        }
        assert!(path_from_svg("M0 0 A1e75 1e75 0 0 1 1e75 0 Z").is_err());
        let many = format!("M0 0{}", " a1e-4 1e9 0 01 1e9 1e9".repeat(1000));
        assert!(path_from_svg(&many).unwrap_err().contains("more than"));
    }

    /// Red when the count is lower than what kurbo makes, whatever way the numbers are written.
    #[test]
    fn no_path_has_more_curves_than_were_counted() {
        for text in [
            "M0 0 L10 0 10 10 Z",
            "M0,0A500 500 0 1 1 1000 0A500,500,0,1,1,0 0z",
            "m10-10a5 5 0 01.5.5a1e3 20 30 11-500 7e2 5 5 0 0010 10",
            "M900000 0 a1 300 45 1 0 -900000 10 h5-5v.5.5 q1 2 3 4t5 6 c1 2 3 4 5 6s1 2 3 4",
            "M1000000 1000000 A3 4 0 0 1 -1000000 -1000000",
        ] {
            let path = path_from_svg(text).unwrap();
            assert!(path.elements().len() <= most_elements(text).unwrap(), "{text}");
        }
        assert!(path_from_svg("L10 10").is_err() && path_from_svg("M0 0 A5 5 0 2 0 9 9").is_err());
        assert!(path_from_svg("").unwrap().elements().is_empty());
    }
}
