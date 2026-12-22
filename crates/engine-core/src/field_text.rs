//! Text typed into number and key fields: arithmetic expressions (`300+50`, `(500-20)/2`), the way a
//! number is shown, and which `value` a committed metrics field sets.
//!
//! Every function takes untrusted text: expressions are capped in length and nesting, and a result
//! that is not finite (a division by zero, an overflow) is an error.

use serde_json::{Value, json};

/// Most decimals a field shows.
const DECIMALS: i32 = 2;
/// Longest arithmetic expression a number field evaluates, in bytes.
pub const MAX_EXPRESSION_BYTES: usize = 256;
/// Deepest nesting of parentheses and signs in front of a number an expression may have.
pub const MAX_EXPRESSION_DEPTH: usize = 32;

/// Why a text is not a number.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NumberError {
    #[error("the field is empty")]
    Empty,
    #[error("the expression is longer than {MAX_EXPRESSION_BYTES} bytes")]
    TooLong,
    #[error("the expression nests deeper than {MAX_EXPRESSION_DEPTH} levels")]
    TooDeep,
    #[error("unexpected `{found}` at character {at}")]
    Unexpected { found: char, at: usize },
    #[error("the expression ends too soon")]
    UnexpectedEnd,
    #[error("the result is not a finite number")]
    NotFinite,
}

/// `n` as a field shows it: at most two decimals, no trailing zeros, no negative zero. Empty for a number that
/// is not finite.
pub fn format_number(n: f64) -> String {
    if !n.is_finite() {
        return String::new();
    }
    let scale = 10f64.powi(DECIMALS);
    let rounded = (n * scale).round() / scale;
    // Past about 1e306 the scaled value overflows; such a number has no decimals to round anyway.
    let rounded = if !rounded.is_finite() {
        n
    } else if rounded == 0.0 {
        0.0
    } else {
        rounded
    };
    let text = format!("{rounded:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A number typed into a field: a plain number, or an expression of numbers with `+ - * /`, unary signs and
/// parentheses, worth its result.
pub fn parse_number(text: &str) -> Result<f64, NumberError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(NumberError::Empty);
    }
    if let Ok(n) = text.parse::<f64>() {
        return if n.is_finite() { Ok(n) } else { Err(NumberError::NotFinite) };
    }
    if text.len() > MAX_EXPRESSION_BYTES {
        return Err(NumberError::TooLong);
    }
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut p = Parser { chars: &chars, pos: 0 };
    let n = p.expression(0)?;
    if let Some(&found) = p.chars.get(p.pos) {
        return Err(NumberError::Unexpected { found, at: p.pos });
    }
    if n.is_finite() { Ok(n) } else { Err(NumberError::NotFinite) }
}

/// Recursive-descent reader; `depth` counts parentheses and stacked signs.
struct Parser<'a> {
    chars: &'a [char],
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn expression(&mut self, depth: usize) -> Result<f64, NumberError> {
        let mut value = self.term(depth)?;
        while let Some(op @ ('+' | '-')) = self.peek() {
            self.pos += 1;
            let rhs = self.term(depth)?;
            value = if op == '+' { value + rhs } else { value - rhs };
        }
        Ok(value)
    }

    fn term(&mut self, depth: usize) -> Result<f64, NumberError> {
        let mut value = self.unary(depth)?;
        while let Some(op @ ('*' | '/')) = self.peek() {
            self.pos += 1;
            let rhs = self.unary(depth)?;
            if op == '/' && rhs == 0.0 {
                return Err(NumberError::NotFinite);
            }
            value = if op == '*' { value * rhs } else { value / rhs };
        }
        Ok(value)
    }

    fn unary(&mut self, depth: usize) -> Result<f64, NumberError> {
        if depth > MAX_EXPRESSION_DEPTH {
            return Err(NumberError::TooDeep);
        }
        match self.peek() {
            Some('-') => {
                self.pos += 1;
                Ok(-self.unary(depth + 1)?)
            }
            Some('+') => {
                self.pos += 1;
                self.unary(depth + 1)
            }
            Some('(') => {
                self.pos += 1;
                let value = self.expression(depth + 1)?;
                match self.peek() {
                    Some(')') => {
                        self.pos += 1;
                        Ok(value)
                    }
                    Some(found) => Err(NumberError::Unexpected { found, at: self.pos }),
                    None => Err(NumberError::UnexpectedEnd),
                }
            }
            Some(c) if c.is_ascii_digit() || c == '.' => self.number(),
            Some(found) => Err(NumberError::Unexpected { found, at: self.pos }),
            None => Err(NumberError::UnexpectedEnd),
        }
    }

    fn number(&mut self) -> Result<f64, NumberError> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.pos += 1;
        }
        let text: String = self.chars.get(start..self.pos).unwrap_or_default().iter().collect();
        text.parse::<f64>().map_err(|_| NumberError::Unexpected { found: text.chars().next().unwrap_or('.'), at: start })
    }
}

/// A metric as a key-or-number field holds it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyedValue {
    /// The metric as it is; `None` for a sidebearing of an empty layer.
    pub value: Option<f64>,
    /// The metrics key that applies, as a field shows it (`=H`, `==40`, `=+18`).
    pub key: Option<String>,
    /// Automatic alignment sets the metric: the value is the derived one and the key the offset key.
    pub derived: bool,
}

/// The `value` a committed key-or-number `text` sets: a number, a key, the metric's current number for an
/// emptied field that held a key (which removes the key), or `=+0` for an emptied derived offset. `None`:
/// nothing to set.
pub fn commit_key_or_number(text: &str, current: &KeyedValue) -> Option<Value> {
    let t = text.trim();
    if t.is_empty() {
        if current.derived {
            return current.key.as_ref().map(|_| json!("=+0"));
        }
        return current.key.as_ref().and(current.value).map(|v| json!(v));
    }
    match parse_number(t) {
        Ok(n) => Some(json!(n)),
        Err(_) => Some(json!(t)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions_evaluate() {
        assert_eq!(parse_number("(500-20)/2"), Ok(240.0));
        assert_eq!(parse_number(" 300+50 "), Ok(350.0));
        assert_eq!(parse_number("-(2+3)*2"), Ok(-10.0));
        assert_eq!(parse_number("12.5"), Ok(12.5));
    }

    #[test]
    fn bad_input_is_an_error_not_a_crash() {
        assert_eq!(parse_number("1/0"), Err(NumberError::NotFinite));
        assert_eq!(parse_number(""), Err(NumberError::Empty));
        assert!(parse_number("2+").is_err());
        assert!(parse_number("(1+2").is_err());
        assert!(parse_number("H").is_err());
        let deep = format!("{}1{}", "(".repeat(40), ")".repeat(40));
        assert_eq!(parse_number(&deep), Err(NumberError::TooDeep));
        let long_deep = format!("{}1{}", "(".repeat(200), ")".repeat(200));
        assert_eq!(parse_number(&long_deep), Err(NumberError::TooLong));
        let signs = format!("{}1", "-".repeat(200));
        assert_eq!(parse_number(&signs), Err(NumberError::TooDeep));
        assert_eq!(parse_number(&"1+".repeat(200)), Err(NumberError::TooLong));
        assert_eq!(parse_number("1e999"), Err(NumberError::NotFinite));
    }

    #[test]
    fn numbers_show_with_two_decimals_trimmed() {
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(12.0), "12");
        assert_eq!(format_number(-0.001), "0");
        assert_eq!(format_number(1.005 * 1000.0), "1005");
        assert_eq!(format_number(f64::NAN), "");
        assert!(!format_number(f64::MAX).contains("inf"));
    }

    #[test]
    fn commit_follows_the_key_state() {
        let keyed = KeyedValue { value: Some(50.0), key: Some("=H".into()), derived: false };
        assert_eq!(commit_key_or_number("", &keyed), Some(json!(50.0)));
        assert_eq!(commit_key_or_number("=n+5", &keyed), Some(json!("=n+5")));
        assert_eq!(commit_key_or_number("10+5", &keyed), Some(json!(15.0)));
        let derived = KeyedValue { value: Some(30.0), key: Some("=+18".into()), derived: true };
        assert_eq!(commit_key_or_number("", &derived), Some(json!("=+0")));
        assert_eq!(commit_key_or_number("", &KeyedValue { value: Some(5.0), ..KeyedValue::default() }), None);
    }
}
