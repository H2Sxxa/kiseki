//! Compile-time constant arithmetic evaluator for `.dmk` `let` bindings and numeric expressions.

use std::collections::HashMap;

use kiseki_ir::Vec3;

use crate::error::DslError;
use crate::parser::behavior::BehaviorVal;

/// Typed compile-time value bound by `let <name> = <expr>` or a template parameter.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ConstVal {
    Scalar(f64),
    Vec3(Vec3),
    Color([f32; 4]),
    /// Resolved `shot` identifier in `EvalEnv.shots`.
    Shot(String),
    /// Resolved `behavior` value (composed triggers, bursts, and spell-clock triggers).
    Behavior(BehaviorVal),
    /// Resolved `emitter` identifier in `EvalEnv.emitters`.
    Emitter(String),
    /// Opaque symbol identifier (e.g. an entity tag name passed as a parameter).
    Symbol(String),
}

/// Compile-time table of typed `let <name> = <expr>` constants and active template parameters.
pub(crate) type ConstEnv = HashMap<String, ConstVal>;

/// Evaluates a scalar numeric expression (`+`, `-`, `*`, `/`, `%`, unary `-`/`+`, parentheses,
/// numeric literals, built-in constants `pi`/`tau`/`e`, built-in math functions, and `let`
/// constant identifiers) at compile time.
pub(crate) fn eval_f64_expr(text: &str, consts: &ConstEnv, line: usize) -> Result<f64, DslError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "expected numeric expression".to_owned(),
        });
    }
    // Zero-overhead fast path for plain numeric literals.
    if let Ok(v) = trimmed.parse::<f64>() {
        return Ok(v);
    }
    let mut parser = ExprParser {
        src: trimmed.as_bytes(),
        pos: 0,
        consts,
        line,
    };
    let val = parser.parse_add_sub()?;
    parser.skip_ws();
    if parser.pos < parser.src.len() {
        return Err(DslError::Parse {
            line,
            message: format!("unexpected trailing tokens in numeric expression '{trimmed}'"),
        });
    }
    if !val.is_finite() {
        return Err(DslError::Parse {
            line,
            message: format!("numeric expression '{trimmed}' evaluated to non-finite value"),
        });
    }
    Ok(val)
}

struct ExprParser<'a> {
    src: &'a [u8],
    pos: usize,
    consts: &'a ConstEnv,
    line: usize,
}

impl<'a> ExprParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.get(self.pos).copied()
    }

    fn parse_add_sub(&mut self) -> Result<f64, DslError> {
        let mut lhs = self.parse_mul_div()?;
        loop {
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    lhs += self.parse_mul_div()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    lhs -= self.parse_mul_div()?;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul_div(&mut self) -> Result<f64, DslError> {
        let mut lhs = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    lhs *= self.parse_unary()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    if rhs == 0.0 {
                        return Err(DslError::Parse {
                            line: self.line,
                            message: "division by zero in constant expression".to_owned(),
                        });
                    }
                    lhs /= rhs;
                }
                Some(b'%') => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    if rhs == 0.0 {
                        return Err(DslError::Parse {
                            line: self.line,
                            message: "modulo by zero in constant expression".to_owned(),
                        });
                    }
                    lhs = lhs.rem_euclid(rhs);
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<f64, DslError> {
        match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                Ok(-self.parse_unary()?)
            }
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary()
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<f64, DslError> {
        match self.peek() {
            Some(b'(') => {
                self.pos += 1;
                let inner = self.parse_add_sub()?;
                if self.peek() != Some(b')') {
                    return Err(DslError::Parse {
                        line: self.line,
                        message: "missing closing ')' in numeric expression".to_owned(),
                    });
                }
                self.pos += 1;
                Ok(inner)
            }
            Some(b) if b.is_ascii_digit() || b == b'.' => {
                let start = self.pos;
                while self.pos < self.src.len()
                    && (self.src[self.pos].is_ascii_digit() || self.src[self.pos] == b'.')
                {
                    self.pos += 1;
                }
                let raw = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or("");
                raw.parse::<f64>().map_err(|_| DslError::Parse {
                    line: self.line,
                    message: format!("invalid numeric literal '{raw}'"),
                })
            }
            Some(b) if b.is_ascii_alphabetic() || b == b'_' => {
                let start = self.pos;
                while self.pos < self.src.len()
                    && (self.src[self.pos].is_ascii_alphanumeric() || self.src[self.pos] == b'_')
                {
                    self.pos += 1;
                }
                let ident = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or("");
                if self.peek() == Some(b'(') {
                    self.pos += 1;
                    let mut args = Vec::new();
                    if self.peek() != Some(b')') {
                        loop {
                            args.push(self.parse_add_sub()?);
                            match self.peek() {
                                Some(b',') => {
                                    self.pos += 1;
                                }
                                Some(b')') => break,
                                _ => {
                                    return Err(DslError::Parse {
                                        line: self.line,
                                        message: format!(
                                            "expected ',' or ')' in call to '{ident}(...)'"
                                        ),
                                    });
                                }
                            }
                        }
                    }
                    self.pos += 1;
                    return eval_builtin_fn(ident, &args, self.line);
                }
                if let Some(val) = self.consts.get(ident) {
                    return match val {
                        ConstVal::Scalar(v) => Ok(*v),
                        ConstVal::Vec3(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is a 3D vector, cannot be used as a scalar"
                            ),
                        }),
                        ConstVal::Color(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is a color, cannot be used as a scalar"
                            ),
                        }),
                        ConstVal::Shot(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is a shot, cannot be used as a scalar"
                            ),
                        }),
                        ConstVal::Behavior(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is a behavior, cannot be used as a scalar"
                            ),
                        }),
                        ConstVal::Emitter(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is an emitter, cannot be used as a scalar"
                            ),
                        }),
                        ConstVal::Symbol(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is a symbol, cannot be used as a scalar"
                            ),
                        }),
                    };
                }
                match ident {
                    "pi" | "PI" => Ok(std::f64::consts::PI),
                    "tau" | "TAU" => Ok(std::f64::consts::TAU),
                    "e" | "E" => Ok(std::f64::consts::E),
                    _ => Err(DslError::Parse {
                        line: self.line,
                        message: format!("unknown constant '{ident}' in numeric expression"),
                    }),
                }
            }
            _ => Err(DslError::Parse {
                line: self.line,
                message: "unexpected token in numeric expression".to_owned(),
            }),
        }
    }
}

fn eval_builtin_fn(name: &str, args: &[f64], line: usize) -> Result<f64, DslError> {
    let check_arity = |expected: usize| -> Result<(), DslError> {
        if args.len() != expected {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "function '{name}' expects {expected} argument(s), found {}",
                    args.len()
                ),
            });
        }
        Ok(())
    };

    let result = match name {
        "sin" => {
            check_arity(1)?;
            args[0].sin()
        }
        "cos" => {
            check_arity(1)?;
            args[0].cos()
        }
        "tan" => {
            check_arity(1)?;
            args[0].tan()
        }
        "sin_deg" => {
            check_arity(1)?;
            args[0].to_radians().sin()
        }
        "cos_deg" => {
            check_arity(1)?;
            args[0].to_radians().cos()
        }
        "tan_deg" => {
            check_arity(1)?;
            args[0].to_radians().tan()
        }
        "asin" => {
            check_arity(1)?;
            args[0].asin()
        }
        "acos" => {
            check_arity(1)?;
            args[0].acos()
        }
        "atan" => {
            check_arity(1)?;
            args[0].atan()
        }
        "rad" => {
            check_arity(1)?;
            args[0].to_radians()
        }
        "deg" => {
            check_arity(1)?;
            args[0].to_degrees()
        }
        "sqrt" => {
            check_arity(1)?;
            if args[0] < 0.0 {
                return Err(DslError::Parse {
                    line,
                    message: format!("sqrt({}) requires a non-negative argument", args[0]),
                });
            }
            args[0].sqrt()
        }
        "abs" => {
            check_arity(1)?;
            args[0].abs()
        }
        "floor" => {
            check_arity(1)?;
            args[0].floor()
        }
        "ceil" => {
            check_arity(1)?;
            args[0].ceil()
        }
        "round" => {
            check_arity(1)?;
            args[0].round()
        }
        "fract" => {
            check_arity(1)?;
            args[0].fract()
        }
        "sign" => {
            check_arity(1)?;
            if args[0] == 0.0 {
                0.0
            } else {
                args[0].signum()
            }
        }
        "exp" => {
            check_arity(1)?;
            args[0].exp()
        }
        "ln" => {
            check_arity(1)?;
            if args[0] <= 0.0 {
                return Err(DslError::Parse {
                    line,
                    message: format!("ln({}) requires a positive argument", args[0]),
                });
            }
            args[0].ln()
        }
        "pow" => {
            check_arity(2)?;
            args[0].powf(args[1])
        }
        "min" => {
            check_arity(2)?;
            args[0].min(args[1])
        }
        "max" => {
            check_arity(2)?;
            args[0].max(args[1])
        }
        "atan2" => {
            check_arity(2)?;
            args[0].atan2(args[1])
        }
        "hash01" => {
            check_arity(2)?;
            splitmix_hash01(args[0], args[1])
        }
        "hash" => {
            check_arity(2)?;
            splitmix_hash01(args[0], args[1]) * 2.0 - 1.0
        }
        "mod" => {
            check_arity(2)?;
            if args[1] == 0.0 {
                return Err(DslError::Parse {
                    line,
                    message: "mod(..., 0) division by zero".to_owned(),
                });
            }
            args[0].rem_euclid(args[1])
        }
        "clamp" => {
            check_arity(3)?;
            if args[1] > args[2] {
                return Err(DslError::Parse {
                    line,
                    message: format!(
                        "clamp(x, lo, hi) requires lo <= hi, found lo={} > hi={}",
                        args[1], args[2]
                    ),
                });
            }
            args[0].clamp(args[1], args[2])
        }
        "lerp" => {
            check_arity(3)?;
            args[0] + (args[1] - args[0]) * args[2]
        }
        "smoothstep" => {
            check_arity(3)?;
            let denom = args[1] - args[0];
            if denom == 0.0 {
                return Err(DslError::Parse {
                    line,
                    message: "smoothstep(edge0, edge1, x) requires edge0 != edge1".to_owned(),
                });
            }
            let t = ((args[2] - args[0]) / denom).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        }
        _ => {
            return Err(DslError::Parse {
                line,
                message: format!("unknown math function '{name}'"),
            });
        }
    };

    if !result.is_finite() {
        return Err(DslError::Parse {
            line,
            message: format!("math function '{name}' evaluated to non-finite value"),
        });
    }
    Ok(result)
}

/// Deterministic stateless SplitMix64 hash mapping `(a, b)` into `[0.0, 1.0)`.
fn splitmix_hash01(a: f64, b: f64) -> f64 {
    let mut x = a.to_bits().wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ b.to_bits().wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ 0x94D0_49BB_1331_11EB;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    // Use top 53 bits for uniform IEEE-754 f64 in [0, 1).
    ((x >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
}

/// Evaluates a compile-time boolean condition (`||`, `&&`, `!`, `(...)`, `true`, `false`,
/// and numeric comparisons `==`, `!=`, `<=`, `>=`, `<`, `>`).
pub(crate) fn eval_bool_expr(text: &str, consts: &ConstEnv, line: usize) -> Result<bool, DslError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "expected boolean condition".to_owned(),
        });
    }
    eval_or(trimmed, consts, line)
}

fn eval_or(expr: &str, consts: &ConstEnv, line: usize) -> Result<bool, DslError> {
    if let Some((lhs, rhs)) = split_top_level_op(expr, "||") {
        return Ok(eval_or(lhs, consts, line)? || eval_and(rhs, consts, line)?);
    }
    eval_and(expr, consts, line)
}

fn eval_and(expr: &str, consts: &ConstEnv, line: usize) -> Result<bool, DslError> {
    if let Some((lhs, rhs)) = split_top_level_op(expr, "&&") {
        return Ok(eval_and(lhs, consts, line)? && eval_not(rhs, consts, line)?);
    }
    eval_not(expr, consts, line)
}

fn eval_not(expr: &str, consts: &ConstEnv, line: usize) -> Result<bool, DslError> {
    let trimmed = expr.trim();
    if let Some(rest) = trimmed.strip_prefix('!') {
        if !rest.starts_with('=') {
            return Ok(!eval_not(rest, consts, line)?);
        }
    }
    if let Some(inner) = strip_outer_parens(trimmed) {
        return eval_or(inner, consts, line);
    }
    if trimmed == "true" {
        return Ok(true);
    }
    if trimmed == "false" {
        return Ok(false);
    }
    for op in ["==", "!=", "<=", ">=", "<", ">"] {
        if let Some((lhs, rhs)) = split_top_level_op(trimmed, op) {
            let a = eval_f64_expr(lhs, consts, line)?;
            let b = eval_f64_expr(rhs, consts, line)?;
            let res = match op {
                "==" => (a - b).abs() <= 1e-9,
                "!=" => (a - b).abs() > 1e-9,
                "<=" => a <= b + 1e-9,
                ">=" => a + 1e-9 >= b,
                "<" => a < b - 1e-9,
                ">" => a > b + 1e-9,
                _ => unreachable!(),
            };
            return Ok(res);
        }
    }
    Err(DslError::Parse {
        line,
        message: format!("invalid boolean condition '{trimmed}'"),
    })
}

fn strip_outer_parens(s: &str) -> Option<&str> {
    if !(s.starts_with('(') && s.ends_with(')')) {
        return None;
    }
    let mut depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    if idx + 1 == s.len() {
                        return Some(&s[1..s.len() - 1]);
                    }
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top_level_op<'a>(input: &'a str, op: &str) -> Option<(&'a str, &'a str)> {
    let bytes = input.as_bytes();
    let op_bytes = op.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i + op_bytes.len() <= bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ if depth == 0 && &bytes[i..i + op_bytes.len()] == op_bytes => {
                // Avoid matching `<` or `>` as prefix of `<=` / `>=`, or `=` inside `==`/`!=`.
                if op.len() == 1 && i + 1 < bytes.len() && bytes[i + 1] == b'=' {
                    i += 2;
                    continue;
                }
                return Some((&input[..i], &input[i + op_bytes.len()..]));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Evaluates a 3D vector expression supporting `(x, y, z)` literals, `Vec3` constants,
/// `v1 + v2`, `v1 - v2`, unary `-v`, `v * s`, `s * v`, and `v / s`.
pub(crate) fn eval_vec3_expr(
    text: &str,
    consts: &ConstEnv,
    line: usize,
) -> Result<Vec3, DslError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "expected 3D vector expression".to_owned(),
        });
    }
    eval_vec3_add_sub(trimmed, consts, line)
}

fn eval_vec3_add_sub(expr: &str, consts: &ConstEnv, line: usize) -> Result<Vec3, DslError> {
    let trimmed = expr.trim();
    if let Some((idx, op)) = rfind_top_level_add_sub(trimmed) {
        let lhs = eval_vec3_add_sub(&trimmed[..idx], consts, line)?;
        let rhs = eval_vec3_mul_div(&trimmed[idx + 1..], consts, line)?;
        return Ok(if op == '+' { lhs + rhs } else { lhs - rhs });
    }
    eval_vec3_mul_div(trimmed, consts, line)
}

fn eval_vec3_mul_div(expr: &str, consts: &ConstEnv, line: usize) -> Result<Vec3, DslError> {
    let trimmed = expr.trim();
    if let Some((idx, op)) = rfind_top_level_mul_div(trimmed) {
        let lhs_str = trimmed[..idx].trim();
        let rhs_str = trimmed[idx + 1..].trim();
        if op == '*' {
            if let Ok(v) = eval_vec3_mul_div(lhs_str, consts, line) {
                let s = eval_f64_expr(rhs_str, consts, line)?;
                return Ok(Vec3::new(v.x * s, v.y * s, v.z * s));
            }
            let s = eval_f64_expr(lhs_str, consts, line)?;
            let v = eval_vec3_primary(rhs_str, consts, line)?;
            return Ok(Vec3::new(v.x * s, v.y * s, v.z * s));
        } else {
            let v = eval_vec3_mul_div(lhs_str, consts, line)?;
            let s = eval_f64_expr(rhs_str, consts, line)?;
            if s == 0.0 {
                return Err(DslError::Parse {
                    line,
                    message: "division by zero in 3D vector expression".to_owned(),
                });
            }
            return Ok(Vec3::new(v.x / s, v.y / s, v.z / s));
        }
    }
    eval_vec3_primary(trimmed, consts, line)
}

fn eval_vec3_primary(expr: &str, consts: &ConstEnv, line: usize) -> Result<Vec3, DslError> {
    let trimmed = expr.trim();
    if let Some(rest) = trimmed.strip_prefix('-') {
        let v = eval_vec3_primary(rest, consts, line)?;
        return Ok(Vec3::new(-v.x, -v.y, -v.z));
    }
    if let Some(rest) = trimmed.strip_prefix('+') {
        return eval_vec3_primary(rest, consts, line);
    }
    if let Some(val) = consts.get(trimmed) {
        return match val {
            ConstVal::Vec3(v) => Ok(*v),
            _ => Err(DslError::Parse {
                line,
                message: format!("constant '{trimmed}' is not a 3D vector"),
            }),
        };
    }
    if let Some(inner) = strip_outer_parens(trimmed) {
        let comps = crate::parser::split_top_level(inner, ',');
        if comps.len() == 3 {
            return Ok(Vec3::new(
                eval_f64_expr(comps[0].trim(), consts, line)?,
                eval_f64_expr(comps[1].trim(), consts, line)?,
                eval_f64_expr(comps[2].trim(), consts, line)?,
            ));
        }
        return eval_vec3_add_sub(inner, consts, line);
    }
    let comps = crate::parser::split_top_level(trimmed, ',');
    if comps.len() == 3 {
        return Ok(Vec3::new(
            eval_f64_expr(comps[0].trim(), consts, line)?,
            eval_f64_expr(comps[1].trim(), consts, line)?,
            eval_f64_expr(comps[2].trim(), consts, line)?,
        ));
    }
    Err(DslError::Parse {
        line,
        message: format!("expected 3D vector expression, found '{trimmed}'"),
    })
}

fn rfind_top_level_add_sub(input: &str) -> Option<(usize, char)> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut found = None;
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b'+' | b'-' if depth == 0 && idx > 0 => {
                // Skip unary +/- immediately after another operator or `(`.
                let prev = input[..idx].trim_end().as_bytes().last().copied();
                if !matches!(prev, None | Some(b'+' | b'-' | b'*' | b'/' | b'(' | b',')) {
                    found = Some((idx, b as char));
                }
            }
            _ => {}
        }
    }
    found
}

fn rfind_top_level_mul_div(input: &str) -> Option<(usize, char)> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut found = None;
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b'*' | b'/' if depth == 0 => {
                found = Some((idx, b as char));
            }
            _ => {}
        }
    }
    found
}
