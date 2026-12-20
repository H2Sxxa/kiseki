//! Compile-time constant arithmetic evaluator for `.dmk` `let` bindings and numeric expressions.

use std::collections::HashMap;

use crate::error::DslError;

/// Compile-time table of scalar `let <name> = <expr>` constants.
pub(crate) type ConstEnv = HashMap<String, f64>;

/// Evaluates a scalar numeric expression (`+`, `-`, `*`, `/`, unary `-`/`+`, parentheses,
/// numeric literals, and `let` constant identifiers) at compile time.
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
                self.consts.get(ident).copied().ok_or_else(|| DslError::Parse {
                    line: self.line,
                    message: format!("unknown constant '{ident}' in numeric expression"),
                })
            }
            _ => Err(DslError::Parse {
                line: self.line,
                message: "unexpected token in numeric expression".to_owned(),
            }),
        }
    }
}
