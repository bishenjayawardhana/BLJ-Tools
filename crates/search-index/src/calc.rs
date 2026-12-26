//! Safe, zero-dependency recursive-descent math expression evaluator for instant Spotlight calculations.
//! Supports +, -, *, /, %, ^, parentheses, unary minus, and decimals.

pub fn eval_expression(input: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Must contain at least one digit and one operator (or parentheses) so plain numbers don't hijack app search
    let has_digit = trimmed.chars().any(|c| c.is_ascii_digit());
    let has_op = trimmed
        .chars()
        .any(|c| matches!(c, '+' | '-' | '*' | '/' | '%' | '^' | '(' | ')'));
    if !has_digit || !has_op {
        return None;
    }

    let tokens = tokenize(trimmed)?;
    let mut pos = 0;
    let val = parse_add_sub(&tokens, &mut pos)?;
    if pos != tokens.len() || !val.is_finite() {
        return None;
    }
    Some(val)
}

pub fn format_number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Instant offline unit conversion (e.g. `100 km to mi`, `72 f to c`, `10 kg to lb`, `4 gb to mb`).
pub fn eval_unit_conversion(input: &str) -> Option<(String, String)> {
    let lower = input.trim().to_ascii_lowercase();
    let (lhs, rhs) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" in "))?;
    let to_unit = rhs.trim();
    let mut parts = lhs.split_whitespace();
    let num_str = parts.next()?;
    let from_unit = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let val: f64 = num_str.parse().ok()?;
    if !val.is_finite() {
        return None;
    }

    let (converted, out_label) = match (from_unit, to_unit) {
        ("km", "mi" | "miles") => (val * 0.621_371, "mi"),
        ("mi" | "miles", "km") => (val / 0.621_371, "km"),
        ("m", "ft" | "feet") => (val * 3.280_84, "ft"),
        ("ft" | "feet", "m") => (val / 3.280_84, "m"),
        ("cm", "in" | "inch" | "inches") => (val / 2.54, "in"),
        ("in" | "inch" | "inches", "cm") => (val * 2.54, "cm"),
        ("kg", "lb" | "lbs") => (val * 2.204_622_6, "lb"),
        ("lb" | "lbs", "kg") => (val / 2.204_622_6, "kg"),
        ("c" | "celsius", "f" | "fahrenheit") => (val * 9.0 / 5.0 + 32.0, "°F"),
        ("f" | "fahrenheit", "c" | "celsius") => ((val - 32.0) * 5.0 / 9.0, "°C"),
        ("gb", "mb") => (val * 1024.0, "MB"),
        ("mb", "gb") => (val / 1024.0, "GB"),
        ("mb", "kb") => (val * 1024.0, "KB"),
        ("kb", "mb") => (val / 1024.0, "MB"),
        ("tb", "gb") => (val * 1024.0, "GB"),
        _ => return None,
    };

    let formatted = format_number((converted * 1000.0).round() / 1000.0);
    Some((
        format!("{formatted} {out_label}"),
        format!("Unit Converter · {val} {from_unit} → {out_label}"),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Token {
    Num(f64),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    LParen,
    RParen,
}

fn tokenize(s: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' => i += 1,
            b'+' => {
                out.push(Token::Plus);
                i += 1;
            }
            b'-' => {
                out.push(Token::Minus);
                i += 1;
            }
            b'*' => {
                out.push(Token::Star);
                i += 1;
            }
            b'/' => {
                out.push(Token::Slash);
                i += 1;
            }
            b'%' => {
                out.push(Token::Percent);
                i += 1;
            }
            b'^' => {
                out.push(Token::Caret);
                i += 1;
            }
            b'(' => {
                out.push(Token::LParen);
                i += 1;
            }
            b')' => {
                out.push(Token::RParen);
                i += 1;
            }
            b'0'..=b'9' | b'.' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
                let num: f64 = s[start..i].parse().ok()?;
                out.push(Token::Num(num));
            }
            _ => return None,
        }
    }
    Some(out)
}

fn parse_add_sub(tokens: &[Token], pos: &mut usize) -> Option<f64> {
    let mut lhs = parse_mul_div(tokens, pos)?;
    while *pos < tokens.len() {
        match tokens[*pos] {
            Token::Plus => {
                *pos += 1;
                lhs += parse_mul_div(tokens, pos)?;
            }
            Token::Minus => {
                *pos += 1;
                lhs -= parse_mul_div(tokens, pos)?;
            }
            _ => break,
        }
    }
    Some(lhs)
}

fn parse_mul_div(tokens: &[Token], pos: &mut usize) -> Option<f64> {
    let mut lhs = parse_pow(tokens, pos)?;
    while *pos < tokens.len() {
        match tokens[*pos] {
            Token::Star => {
                *pos += 1;
                lhs *= parse_pow(tokens, pos)?;
            }
            Token::Slash => {
                *pos += 1;
                let rhs = parse_pow(tokens, pos)?;
                if rhs.abs() < 1e-15 {
                    return None;
                }
                lhs /= rhs;
            }
            Token::Percent => {
                *pos += 1;
                let rhs = parse_pow(tokens, pos)?;
                if rhs.abs() < 1e-15 {
                    return None;
                }
                lhs %= rhs;
            }
            _ => break,
        }
    }
    Some(lhs)
}

fn parse_pow(tokens: &[Token], pos: &mut usize) -> Option<f64> {
    let base = parse_unary(tokens, pos)?;
    if *pos < tokens.len() && tokens[*pos] == Token::Caret {
        *pos += 1;
        let exp = parse_pow(tokens, pos)?;
        return Some(base.powf(exp));
    }
    Some(base)
}

fn parse_unary(tokens: &[Token], pos: &mut usize) -> Option<f64> {
    if *pos < tokens.len() {
        match tokens[*pos] {
            Token::Minus => {
                *pos += 1;
                return Some(-parse_unary(tokens, pos)?);
            }
            Token::Plus => {
                *pos += 1;
                return parse_unary(tokens, pos);
            }
            _ => {}
        }
    }
    parse_primary(tokens, pos)
}

fn parse_primary(tokens: &[Token], pos: &mut usize) -> Option<f64> {
    match *tokens.get(*pos)? {
        Token::Num(n) => {
            *pos += 1;
            Some(n)
        }
        Token::LParen => {
            *pos += 1;
            let val = parse_add_sub(tokens, pos)?;
            if *tokens.get(*pos)? != Token::RParen {
                return None;
            }
            *pos += 1;
            Some(val)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_expressions_with_precedence() {
        assert_eq!(eval_expression("2 + 3 * 4"), Some(14.0));
        assert_eq!(eval_expression("(2 + 3) * 4"), Some(20.0));
        assert_eq!(eval_expression("2^10"), Some(1024.0));
        assert_eq!(eval_expression("-5 + 12.5"), Some(7.5));
        assert_eq!(eval_expression("42"), None); // plain number shouldn't trigger calc
        assert_eq!(eval_expression("10 / 0"), None);
    }

    #[test]
    fn evaluates_unit_conversions() {
        let (res, _) = eval_unit_conversion("100 c to f").unwrap();
        assert_eq!(res, "212 °F");
        let (res2, _) = eval_unit_conversion("2 gb to mb").unwrap();
        assert_eq!(res2, "2048 MB");
        assert!(eval_unit_conversion("hello world").is_none());
    }
}
