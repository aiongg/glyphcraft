//! A Type 2 charstring scanner for the subsetter: it finds the advance width operand and an
//! `endchar` that builds an accented glyph (`seac`), following subroutine calls. It draws
//! nothing. The `seac` reading follows fontTools' `_ClosureGlyphsT2Decompiler` (MIT).
//! Arithmetic operators are evaluated, since their results can be the width, stem edges (which
//! set the length of a hint mask) or the operands of a `seac`.

use crate::limits::{MAX_CFF2_STACK, MAX_SUBR_NESTING};
use crate::{Result, TablesError};

/// Most operators and operands one glyph may execute, subroutine calls included.
pub const MAX_CHARSTRING_OPS: usize = 1 << 20;

/// Most operators and operands one subset executes over all the charstrings of a font (the
/// closure and the `.notdef` width together). Nested subroutines can make every glyph cost
/// [`MAX_CHARSTRING_OPS`], so a per-glyph cap alone lets a small font cost that many times its
/// glyph count; a whole CJK font with heavy subroutines executes well under this.
pub const MAX_FONT_CHARSTRING_OPS: usize = 1 << 26;

/// Elements of the Type 2 transient array.
const TRANSIENT_SIZE: usize = 32;

/// What a charstring declares.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scan {
    /// The width operand (the advance minus `nominalWidthX`), when the charstring has one.
    pub width: Option<f64>,
    /// The base and accent character codes (Standard Encoding) of a `seac` `endchar`.
    pub seac: Option<(u8, u8)>,
}

struct Scanner<'a> {
    local: &'a [&'a [u8]],
    global: &'a [&'a [u8]],
    stack: Vec<f64>,
    /// The transient array of `put` and `get`.
    transient: [f64; TRANSIENT_SIZE],
    stems: usize,
    seen_first: bool,
    ops: usize,
    /// Operations left for the whole font.
    budget: &'a mut usize,
    out: Scan,
}

/// Scans `program` with its local and global subroutines, taking the operations it executes
/// from `budget`, the font's share (start it at [`MAX_FONT_CHARSTRING_OPS`]).
pub fn scan(program: &[u8], local: &[&[u8]], global: &[&[u8]], budget: &mut usize) -> Result<Scan> {
    let mut s = Scanner {
        local,
        global,
        stack: Vec::new(),
        transient: [0.0; TRANSIENT_SIZE],
        stems: 0,
        seen_first: false,
        ops: 0,
        budget,
        out: Scan::default(),
    };
    s.run(program, 0)?;
    Ok(s.out)
}

fn bias(count: usize) -> i64 {
    if count < 1240 {
        107
    } else if count < 33900 {
        1131
    } else {
        32768
    }
}

fn bad(what: &str) -> TablesError {
    TablesError::invalid(format!("a CFF charstring {what}"))
}

/// `v` as an index or a count; `None` for a negative number.
fn array_index(v: f64) -> Option<usize> {
    (v >= 0.0).then_some(v as usize)
}

/// How a charstring stopped.
enum Stop {
    Return,
    End,
}

impl Scanner<'_> {
    /// The width is the extra operand of the first stack-clearing operator.
    fn first(&mut self, expected_even: bool) {
        if !self.seen_first {
            self.seen_first = true;
            let even = self.stack.len().is_multiple_of(2);
            let extra = if expected_even { !even } else { even && !self.stack.is_empty() };
            if extra {
                self.out.width = self.stack.first().copied();
                if !self.stack.is_empty() {
                    self.stack.remove(0);
                }
            }
        }
    }

    fn pop(&mut self) -> Result<f64> {
        self.stack.pop().ok_or_else(|| bad("has an arithmetic operator without its operands"))
    }

    /// Runs the escaped operator `12 op`: an arithmetic operator changes the stack, any other
    /// (flex, `dotsection`) clears it.
    fn escaped(&mut self, op: u8) -> Result<()> {
        let truth = |v: bool| if v { 1.0 } else { 0.0 };
        let result = match op {
            // and, or, add, sub, div, eq, mul
            3 | 4 | 10 | 11 | 12 | 15 | 24 => {
                let (b, a) = (self.pop()?, self.pop()?);
                match op {
                    3 => truth(a != 0.0 && b != 0.0),
                    4 => truth(a != 0.0 || b != 0.0),
                    10 => a + b,
                    11 => a - b,
                    12 if b == 0.0 => return Err(bad("divides by zero")),
                    12 => a / b,
                    15 => truth(a == b),
                    _ => a * b,
                }
            }
            // not, abs, neg, sqrt
            5 => truth(self.pop()? == 0.0),
            9 => self.pop()?.abs(),
            14 => -self.pop()?,
            26 => self.pop()?.max(0.0).sqrt(),
            // drop
            18 => {
                self.pop()?;
                return Ok(());
            }
            // put
            20 => {
                let (at, value) = (self.pop()?, self.pop()?);
                if let Some(slot) = array_index(at).and_then(|at| self.transient.get_mut(at)) {
                    *slot = value;
                }
                return Ok(());
            }
            // get
            21 => {
                let at = self.pop()?;
                array_index(at).and_then(|at| self.transient.get(at)).copied().unwrap_or(0.0)
            }
            // ifelse
            22 => {
                let (v2, v1, s2, s1) = (self.pop()?, self.pop()?, self.pop()?, self.pop()?);
                if v1 <= v2 { s1 } else { s2 }
            }
            // random: any number above 0 and up to 1
            23 => 1.0,
            // dup
            27 => {
                let v = self.pop()?;
                self.stack.push(v);
                v
            }
            // exch
            28 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.stack.push(b);
                a
            }
            // index: a negative argument copies the top element
            29 => {
                let back = array_index(self.pop()?.max(0.0)).unwrap_or(usize::MAX);
                let at = self.stack.len().checked_sub(1).and_then(|last| last.checked_sub(back));
                at.and_then(|at| self.stack.get(at)).copied().ok_or_else(|| bad("copies an operand its stack lacks"))?
            }
            // roll
            30 => {
                let (by, count) = (self.pop()? as i64, array_index(self.pop()?).unwrap_or(usize::MAX));
                let from = self.stack.len().checked_sub(count).ok_or_else(|| bad("rolls more operands than its stack holds"))?;
                if let Some(rolled) = self.stack.get_mut(from..).filter(|r| !r.is_empty()) {
                    let by = usize::try_from(by.rem_euclid(rolled.len() as i64)).unwrap_or(0);
                    rolled.rotate_right(by);
                }
                return Ok(());
            }
            _ => {
                self.stack.clear();
                return Ok(());
            }
        };
        self.stack.push(result);
        Ok(())
    }

    fn run(&mut self, code: &[u8], depth: usize) -> Result<Stop> {
        if depth > MAX_SUBR_NESTING {
            return Err(bad("nests subroutines too deeply"));
        }
        let mut i = 0usize;
        let byte = |at: usize| code.get(at).copied().ok_or_else(|| bad("is cut short"));
        while i < code.len() {
            self.ops += 1;
            if self.ops > MAX_CHARSTRING_OPS {
                return Err(TablesError::TooLarge { what: "the operations of one CFF charstring", limit: MAX_CHARSTRING_OPS });
            }
            *self.budget = self
                .budget
                .checked_sub(1)
                .ok_or(TablesError::TooLarge { what: "the operations of the CFF charstrings of one font", limit: MAX_FONT_CHARSTRING_OPS })?;
            if self.stack.len() > MAX_CFF2_STACK {
                return Err(bad("overflows its stack"));
            }
            let b0 = byte(i)?;
            match b0 {
                32..=246 => {
                    self.stack.push(f64::from(i16::from(b0) - 139));
                    i += 1;
                }
                247..=250 => {
                    let b1 = i16::from(byte(i + 1)?);
                    self.stack.push(f64::from((i16::from(b0) - 247) * 256 + b1 + 108));
                    i += 2;
                }
                251..=254 => {
                    let b1 = i16::from(byte(i + 1)?);
                    self.stack.push(f64::from(-(i16::from(b0) - 251) * 256 - b1 - 108));
                    i += 2;
                }
                28 => {
                    let v = i16::from_be_bytes([byte(i + 1)?, byte(i + 2)?]);
                    self.stack.push(f64::from(v));
                    i += 3;
                }
                255 => {
                    let v = i32::from_be_bytes([byte(i + 1)?, byte(i + 2)?, byte(i + 3)?, byte(i + 4)?]);
                    self.stack.push(f64::from(v) / 65536.0);
                    i += 5;
                }
                1 | 3 | 18 | 23 => {
                    self.first(true);
                    self.stems += self.stack.len() / 2;
                    self.stack.clear();
                    i += 1;
                }
                19 | 20 => {
                    self.first(true);
                    self.stems += self.stack.len() / 2;
                    self.stack.clear();
                    i += 1 + self.stems.div_ceil(8);
                }
                10 | 29 => {
                    let index = self.stack.pop().ok_or_else(|| bad("calls a subroutine without an index"))?;
                    let subrs = if b0 == 10 { self.local } else { self.global };
                    let at = (index as i64).checked_add(bias(subrs.len())).ok_or_else(|| bad("calls a subroutine out of range"))?;
                    let sub = usize::try_from(at).ok().and_then(|at| subrs.get(at)).ok_or_else(|| bad("calls a missing subroutine"))?;
                    i += 1;
                    if let Stop::End = self.run(sub, depth + 1)? {
                        return Ok(Stop::End);
                    }
                }
                11 => return Ok(Stop::Return),
                14 => {
                    self.first(true);
                    if self.stack.len() >= 4 {
                        let code = |v: Option<&f64>| v.map(|v| *v as i64).and_then(|v| u8::try_from(v).ok());
                        let len = self.stack.len();
                        if let (Some(base), Some(accent)) = (code(self.stack.get(len - 2)), code(self.stack.get(len - 1))) {
                            self.out.seac = Some((base, accent));
                        }
                    }
                    return Ok(Stop::End);
                }
                21 => {
                    self.first(true);
                    self.stack.clear();
                    i += 1;
                }
                4 | 22 => {
                    self.first(false);
                    self.stack.clear();
                    i += 1;
                }
                12 => {
                    self.escaped(byte(i + 1)?)?;
                    i += 2;
                }
                _ => {
                    self.stack.clear();
                    i += 1;
                }
            }
        }
        Ok(Stop::Return)
    }
}

/// Encodes `v` as a charstring operand: an integer in the shortest form, otherwise a 16.16
/// fixed number.
pub fn encode_number(v: f64) -> Vec<u8> {
    if v.fract() == 0.0 && (-32768.0..=32767.0).contains(&v) {
        let n = v as i32;
        return match n {
            -107..=107 => vec![(n + 139) as u8],
            108..=1131 => {
                let m = n - 108;
                vec![(m / 256 + 247) as u8, (m % 256) as u8]
            }
            -1131..=-108 => {
                let m = -n - 108;
                vec![(m / 256 + 251) as u8, (m % 256) as u8]
            }
            _ => {
                let [a, b] = (n as i16).to_be_bytes();
                vec![28, a, b]
            }
        };
    }
    let fixed = (v * 65536.0).round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    let mut out = vec![255];
    out.extend_from_slice(&fixed.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn width_and_seac_through_a_subroutine() {
        // 50 (width) 0 0 65 194 endchar: width 50, seac of A (65) and acute (194).
        let mut program = encode_number(50.0);
        for v in [0.0, 0.0, 65.0, 194.0] {
            program.extend(encode_number(v));
        }
        program.push(14);
        assert_eq!(scan(&program, &[], &[], &mut MAX_FONT_CHARSTRING_OPS.clone()).unwrap(), Scan { width: Some(50.0), seac: Some((65, 194)) });

        // The same endchar inside local subroutine 0 (index -107 with the bias of 107).
        let sub = program.clone();
        let call = [encode_number(-107.0), vec![10]].concat();
        assert_eq!(scan(&call, &[&sub], &[], &mut MAX_FONT_CHARSTRING_OPS.clone()).unwrap().seac, Some((65, 194)));
    }

    #[test]
    fn numbers_round_trip_and_hmoveto_width() {
        for v in [0.0, 107.0, -107.0, 108.0, 1131.0, -1131.0, 2000.0, -32768.0, 0.5] {
            let mut p = encode_number(v);
            p.extend(encode_number(10.0));
            p.push(22); // width hmoveto
            p.push(14);
            assert_eq!(scan(&p, &[], &[], &mut MAX_FONT_CHARSTRING_OPS.clone()).unwrap().width, Some(v), "{v}");
        }
    }

    /// A charstring from its steps: operands, then the operator, an escaped one as a negative
    /// number.
    fn program(steps: &[&[i32]]) -> Vec<u8> {
        let mut out = Vec::new();
        for step in steps {
            let (op, operands) = step.split_last().unwrap();
            operands.iter().for_each(|v| out.extend(encode_number(f64::from(*v))));
            match u8::try_from(*op) {
                Ok(op) => out.push(op),
                Err(_) => out.extend([12, (-op) as u8]),
            }
        }
        out
    }

    #[test]
    fn arithmetic_operators_keep_the_width_the_stems_and_the_seac() {
        let run = |p: &[u8]| scan(p, &[], &[], &mut MAX_FONT_CHARSTRING_OPS.clone()).unwrap();
        // The width 50 stays below the quotient of `101 2 div`.
        assert_eq!(run(&program(&[&[50, 101, 2, -12], &[22], &[14]])).width, Some(50.0));
        // The endchar has its four operands when the first one is a quotient.
        assert_eq!(run(&program(&[&[100, 3, -12], &[0, 65, 194, 14]])).seac, Some((65, 194)));
        // Nine stems, one edge a sum: the mask takes two bytes, and the 14 in it is no endchar.
        let mut stems = program(&[&[1, 2, -10]]);
        stems.extend((0..17).flat_map(|_| encode_number(1.0)));
        stems.extend([18, 19, 0xFF, 14]);
        stems.extend(program(&[&[0, 0, 65, 194, 14]]));
        assert_eq!(run(&stems), Scan { width: None, seac: Some((65, 194)) });
        // 1 2 3 roll to 3 1 2 and exchange to 3 2 1; dup and index each add an operand that
        // drop removes; `2 1 4 5 ifelse` leaves 2. So hmoveto has the width 3 and one operand.
        let moved = program(&[&[1, 2, 3, 3, 1, -30], &[-28], &[-27], &[-18], &[1, -29], &[-18], &[4, 5, -22], &[22], &[14]]);
        assert_eq!(run(&moved).width, Some(3.0));
        assert!(scan(&program(&[&[1, 0, -12], &[14]]), &[], &[], &mut MAX_FONT_CHARSTRING_OPS.clone()).is_err());
    }

    #[test]
    fn self_calling_subroutine_is_refused() {
        let sub = [encode_number(-107.0), vec![10]].concat();
        assert!(scan(&sub, &[&sub], &[], &mut MAX_FONT_CHARSTRING_OPS.clone()).is_err());
    }
}
