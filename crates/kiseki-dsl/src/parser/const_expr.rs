//! Compile-time constant arithmetic evaluator for `.dmk` `let` bindings and numeric expressions.

use std::collections::HashMap;

use kiseki_ir::Vec3;

use crate::ast::{SdfExpr, TrajectoryExpr};
use crate::error::DslError;
use crate::parser::behavior::BehaviorVal;
use crate::parser::types::TypeSpec;
use crate::parser::values::ParamDef;

/// Pure single-expression compile-time formula function `fn name(p1[: type], ...) [-> type] = <expr>`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FnDef {
    pub(crate) params: Vec<ParamDef>,
    pub(crate) return_type: Option<TypeSpec>,
    pub(crate) body: String,
}

const MAX_FN_DEPTH: usize = 16;

/// Typed compile-time value bound by `let <name> = <expr>`, `fn`, or a template parameter.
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
    /// Pure compile-time formula function (`fn name(p1, ...) = <expr>`).
    Fn(FnDef),
    /// Compile-time list literal (`[a, b, ...other]`).
    List(Vec<ConstVal>),
    /// Compile-time SDF hitbox expression (`sphere(...)`, `union(...)`, etc.).
    Sdf(SdfExpr),
    /// Compile-time analytical trajectory expression (`linear(...)`, `accel(...)`, etc.).
    Trajectory(TrajectoryExpr),
}

/// Compile-time table of typed `let <name> = <expr>` constants and active template parameters.
pub(crate) type ConstEnv = HashMap<String, ConstVal>;

/// Evaluates a scalar numeric expression (`+`, `-`, `*`, `/`, `%`, unary `-`/`+`, parentheses,
/// `if ... { ... } else { ... }`, `Vec3` component access `.x`/`.y`/`.z`, `len`/`dot`,
/// numeric literals, built-in constants `pi`/`tau`/`e`, built-in & user `fn` functions, and `let`
/// constant identifiers) at compile time.
pub(crate) fn eval_f64_expr(text: &str, consts: &ConstEnv, line: usize) -> Result<f64, DslError> {
    eval_f64_expr_depth(text, consts, line, 0)
}

fn eval_f64_expr_depth(
    text: &str,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<f64, DslError> {
    if depth > MAX_FN_DEPTH {
        return Err(DslError::Parse {
            line,
            message: format!("formula evaluation exceeded maximum nesting depth ({MAX_FN_DEPTH})"),
        });
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "expected numeric expression".to_owned(),
        });
    }
    if let Some(branch) = eval_if_expr_branch(trimmed, consts, line, depth)? {
        return eval_f64_expr_depth(branch, consts, line, depth + 1);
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
        depth,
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
    depth: usize,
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

    fn find_matching_bracket(&self, open_pos: usize) -> Result<usize, DslError> {
        let mut depth = 0usize;
        for i in open_pos..self.src.len() {
            match self.src[i] {
                b'[' => depth += 1,
                b']' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Ok(i);
                    }
                }
                _ => {}
            }
        }
        Err(DslError::Parse {
            line: self.line,
            message: "unclosed '[' in expression".to_owned(),
        })
    }

    fn find_matching_paren(&self, open_pos: usize) -> Result<usize, DslError> {
        let mut depth = 0usize;
        let mut i = open_pos;
        while i < self.src.len() {
            match self.src[i] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && self.src[i] == b')' {
                        return Ok(i);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        Err(DslError::Parse {
            line: self.line,
            message: "missing closing ')' in numeric expression".to_owned(),
        })
    }

    fn peek_vec3_component(&self, pos: usize) -> Option<u8> {
        if pos + 2 <= self.src.len() && self.src[pos] == b'.' {
            let axis = self.src[pos + 1];
            if matches!(axis, b'x' | b'y' | b'z') {
                let next_is_ident = self
                    .src
                    .get(pos + 2)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_');
                if !next_is_ident {
                    return Some(axis);
                }
            }
        }
        None
    }

    fn parse_primary(&mut self) -> Result<f64, DslError> {
        match self.peek() {
            Some(b'(') => {
                let open_pos = self.pos;
                let close_pos = self.find_matching_paren(open_pos)?;
                if let Some(axis) = self.peek_vec3_component(close_pos + 1) {
                    let vec_slice =
                        std::str::from_utf8(&self.src[open_pos..=close_pos]).unwrap_or("");
                    self.pos = close_pos + 3;
                    let v = eval_vec3_expr_depth(vec_slice, self.consts, self.line, self.depth)?;
                    return Ok(extract_vec3_axis(v, axis));
                }
                let inner_str =
                    std::str::from_utf8(&self.src[open_pos + 1..close_pos]).unwrap_or("");
                if inner_str.trim().starts_with("if ") {
                    self.pos = close_pos + 1;
                    return eval_f64_expr_depth(inner_str, self.consts, self.line, self.depth);
                }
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
            Some(b'[') => {
                let start = self.pos;
                let close_lit = self.find_matching_bracket(self.pos)?;
                self.pos = close_lit + 1;
                if self.peek() != Some(b'[') {
                    return Err(DslError::Parse {
                        line: self.line,
                        message: "list literal cannot be used directly as a scalar; index it with '[i]' or pass to 'len(...)'".to_owned(),
                    });
                }
                while self.peek() == Some(b'[') {
                    let close_pos = self.find_matching_bracket(self.pos)?;
                    self.pos = close_pos + 1;
                }
                let slice = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or("");
                let val = eval_const_index_depth(slice, self.consts, self.line, self.depth)?
                    .ok_or_else(|| DslError::Parse {
                        line: self.line,
                        message: format!("invalid index expression '{slice}'"),
                    })?;
                if let Some(axis) = self.peek_vec3_component(self.pos) {
                    self.pos += 2;
                    return match val {
                        ConstVal::Vec3(v) => Ok(extract_vec3_axis(v, axis)),
                        _ => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "'{slice}' is not a 3D vector, cannot access '.{}'",
                                axis as char
                            ),
                        }),
                    };
                }
                match val {
                    ConstVal::Scalar(v) => Ok(v),
                    _ => Err(DslError::Parse {
                        line: self.line,
                        message: format!("'{slice}' is not a scalar value"),
                    }),
                }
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
                    let open_pos = self.pos;
                    let close_pos = self.find_matching_paren(open_pos)?;
                    let args_str =
                        std::str::from_utf8(&self.src[open_pos + 1..close_pos]).unwrap_or("");
                    let call_slice =
                        std::str::from_utf8(&self.src[start..=close_pos]).unwrap_or("");
                    self.pos = close_pos + 1;

                    if let Some(axis) = self.peek_vec3_component(self.pos) {
                        self.pos += 2;
                        let v =
                            eval_vec3_expr_depth(call_slice, self.consts, self.line, self.depth)?;
                        return Ok(extract_vec3_axis(v, axis));
                    }

                    if ident == "len" {
                        let raw_args = split_call_args(args_str);
                        if raw_args.len() != 1 {
                            return Err(DslError::Parse {
                                line: self.line,
                                message: format!(
                                    "function 'len' expects 1 list or vector argument, found {}",
                                    raw_args.len()
                                ),
                            });
                        }
                        if let Some(list) = try_eval_const_list(raw_args[0], self.consts, self.line)? {
                            return Ok(list.len() as f64);
                        }
                        let v =
                            eval_vec3_expr_depth(raw_args[0], self.consts, self.line, self.depth)?;
                        return Ok((v.x * v.x + v.y * v.y + v.z * v.z).sqrt());
                    }

                    if ident == "dot" {
                        let raw_args = split_call_args(args_str);
                        if raw_args.len() != 2 {
                            return Err(DslError::Parse {
                                line: self.line,
                                message: format!(
                                    "function 'dot' expects 2 vector arguments, found {}",
                                    raw_args.len()
                                ),
                            });
                        }
                        let a =
                            eval_vec3_expr_depth(raw_args[0], self.consts, self.line, self.depth)?;
                        let b =
                            eval_vec3_expr_depth(raw_args[1], self.consts, self.line, self.depth)?;
                        return Ok(a.x * b.x + a.y * b.y + a.z * b.z);
                    }

                    if let Some(ConstVal::Fn(fn_def)) = self.consts.get(ident) {
                        if matches!(fn_def.return_type, Some(TypeSpec::Vec3)) {
                            return Err(DslError::Parse {
                                line: self.line,
                                message: format!(
                                    "function '{ident}' returns 'vec3', cannot be used as 'num'"
                                ),
                            });
                        }
                        let local_consts = bind_fn_args(
                            ident,
                            fn_def,
                            args_str,
                            self.consts,
                            self.line,
                            self.depth,
                        )?;
                        return eval_f64_expr_depth(
                            &fn_def.body,
                            &local_consts,
                            self.line,
                            self.depth + 1,
                        );
                    }

                    let raw_args = split_call_args(args_str);
                    let mut args = Vec::with_capacity(raw_args.len());
                    for arg in raw_args {
                        args.push(eval_f64_expr_depth(
                            arg,
                            self.consts,
                            self.line,
                            self.depth,
                        )?);
                    }
                    return eval_builtin_fn(ident, &args, self.line);
                }

                if ident == "list" && self.peek() == Some(b'.') {
                    let saved_pos = self.pos;
                    self.pos += 1;
                    let m_start = self.pos;
                    while self.pos < self.src.len()
                        && (self.src[self.pos].is_ascii_alphanumeric() || self.src[self.pos] == b'_')
                    {
                        self.pos += 1;
                    }
                    let method = std::str::from_utf8(&self.src[m_start..self.pos]).unwrap_or("");
                    if method == "len" && self.peek() == Some(b'(') {
                        let open_pos = self.pos;
                        let close_pos = self.find_matching_paren(open_pos)?;
                        let args_str =
                            std::str::from_utf8(&self.src[open_pos + 1..close_pos]).unwrap_or("");
                        self.pos = close_pos + 1;
                        let raw_args = split_call_args(args_str);
                        if raw_args.len() != 1 {
                            return Err(DslError::Parse {
                                line: self.line,
                                message: format!(
                                    "list.len(...) expects 1 list argument, found {}",
                                    raw_args.len()
                                ),
                            });
                        }
                        let items = eval_const_list_expr(raw_args[0], self.consts, self.line)?;
                        return Ok(items.len() as f64);
                    }
                    if self.peek() == Some(b'(') {
                        let open_pos = self.pos;
                        let close_pos = self.find_matching_paren(open_pos)?;
                        self.pos = close_pos + 1;
                        if self.peek() == Some(b'[') {
                            while self.peek() == Some(b'[') {
                                let close_b = self.find_matching_bracket(self.pos)?;
                                self.pos = close_b + 1;
                            }
                            let slice = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or("");
                            let val = eval_const_index_depth(slice, self.consts, self.line, self.depth)?
                                .ok_or_else(|| DslError::Parse {
                                    line: self.line,
                                    message: format!("invalid index expression '{slice}'"),
                                })?;
                            if let Some(axis) = self.peek_vec3_component(self.pos) {
                                self.pos += 2;
                                return match val {
                                    ConstVal::Vec3(v) => Ok(extract_vec3_axis(v, axis)),
                                    _ => Err(DslError::Parse {
                                        line: self.line,
                                        message: format!(
                                            "'{slice}' is not a 3D vector, cannot access '.{}'",
                                            axis as char
                                        ),
                                    }),
                                };
                            }
                            return match val {
                                ConstVal::Scalar(v) => Ok(v),
                                _ => Err(DslError::Parse {
                                    line: self.line,
                                    message: format!("'{slice}' is not a scalar value"),
                                }),
                            };
                        }
                    }
                    self.pos = saved_pos;
                }

                if self.peek() == Some(b'[') {
                    while self.peek() == Some(b'[') {
                        let close_pos = self.find_matching_bracket(self.pos)?;
                        self.pos = close_pos + 1;
                    }
                    let slice = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or("");
                    let val = eval_const_index_depth(slice, self.consts, self.line, self.depth)?
                        .ok_or_else(|| DslError::Parse {
                            line: self.line,
                            message: format!("invalid index expression '{slice}'"),
                        })?;
                    if let Some(axis) = self.peek_vec3_component(self.pos) {
                        self.pos += 2;
                        return match val {
                            ConstVal::Vec3(v) => Ok(extract_vec3_axis(v, axis)),
                            _ => Err(DslError::Parse {
                                line: self.line,
                                message: format!(
                                    "'{slice}' is not a 3D vector, cannot access '.{}'",
                                    axis as char
                                ),
                            }),
                        };
                    }
                    return match val {
                        ConstVal::Scalar(v) => Ok(v),
                        _ => Err(DslError::Parse {
                            line: self.line,
                            message: format!("'{slice}' is not a scalar value"),
                        }),
                    };
                }

                if let Some(axis) = self.peek_vec3_component(self.pos) {
                    self.pos += 2;
                    return match self.consts.get(ident) {
                        Some(ConstVal::Vec3(v)) => Ok(extract_vec3_axis(*v, axis)),
                        Some(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is not a 3D vector, cannot access '.{}'",
                                axis as char
                            ),
                        }),
                        None => Err(DslError::Parse {
                            line: self.line,
                            message: format!("unknown vector constant '{ident}'"),
                        }),
                    };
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
                        ConstVal::Fn(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!("function '{ident}' must be called with '(...)'"),
                        }),
                        ConstVal::List(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is a list, cannot be used as a scalar"
                            ),
                        }),
                        ConstVal::Sdf(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is an SDF hitbox, cannot be used as a scalar"
                            ),
                        }),
                        ConstVal::Trajectory(_) => Err(DslError::Parse {
                            line: self.line,
                            message: format!(
                                "constant '{ident}' is a trajectory, cannot be used as a scalar"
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
    eval_bool_expr_depth(text, consts, line, 0)
}

fn eval_bool_expr_depth(
    text: &str,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<bool, DslError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "expected boolean condition".to_owned(),
        });
    }
    eval_or(trimmed, consts, line, depth)
}

fn eval_or(expr: &str, consts: &ConstEnv, line: usize, depth: usize) -> Result<bool, DslError> {
    if let Some((lhs, rhs)) = split_top_level_op(expr, "||") {
        return Ok(eval_or(lhs, consts, line, depth)? || eval_and(rhs, consts, line, depth)?);
    }
    eval_and(expr, consts, line, depth)
}

fn eval_and(expr: &str, consts: &ConstEnv, line: usize, depth: usize) -> Result<bool, DslError> {
    if let Some((lhs, rhs)) = split_top_level_op(expr, "&&") {
        return Ok(eval_and(lhs, consts, line, depth)? && eval_not(rhs, consts, line, depth)?);
    }
    eval_not(expr, consts, line, depth)
}

fn eval_not(expr: &str, consts: &ConstEnv, line: usize, depth: usize) -> Result<bool, DslError> {
    let trimmed = expr.trim();
    if let Some(rest) = trimmed.strip_prefix('!') {
        if !rest.starts_with('=') {
            return Ok(!eval_not(rest, consts, line, depth)?);
        }
    }
    if let Some(inner) = strip_outer_parens(trimmed) {
        return eval_or(inner, consts, line, depth);
    }
    if trimmed == "true" {
        return Ok(true);
    }
    if trimmed == "false" {
        return Ok(false);
    }
    for op in ["==", "!=", "<=", ">=", "<", ">"] {
        if let Some((lhs, rhs)) = split_top_level_op(trimmed, op) {
            let a = eval_f64_expr_depth(lhs, consts, line, depth)?;
            let b = eval_f64_expr_depth(rhs, consts, line, depth)?;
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

/// Evaluates an expression-level `if <cond> { <a_expr> } [else if <cond> { <b_expr> }]* else { <c_expr> }`
/// chain, returning the selected branch's raw expression text (or `Ok(None)` if `expr` is not an `if` expression).
pub(crate) fn eval_if_expr_branch<'a>(
    expr: &'a str,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<Option<&'a str>, DslError> {
    let trimmed = expr.trim();
    if !trimmed.starts_with("if ") {
        return Ok(None);
    }
    let mut rest = trimmed;
    let mut chosen: Option<&'a str> = None;
    let mut first = true;

    loop {
        let after_kw = if first {
            first = false;
            rest.strip_prefix("if ").ok_or_else(|| DslError::Parse {
                line,
                message: format!("expected 'if <cond> {{ ... }} else {{ ... }}', found '{trimmed}'"),
            })?
        } else if let Some(s) = rest.strip_prefix("else if ") {
            s
        } else if let Some(s) = rest.strip_prefix("else") {
            let s_trim = s.trim_start();
            if !s_trim.starts_with('{') {
                return Err(DslError::Parse {
                    line,
                    message: format!("expected 'else {{ ... }}' in if-expression, found '{trimmed}'"),
                });
            }
            let close = find_matching_brace_str(s_trim, 0, line)?;
            let body = s_trim[1..close].trim();
            if !s_trim[close + 1..].trim().is_empty() {
                return Err(DslError::Parse {
                    line,
                    message: format!("unexpected trailing tokens after if-expression in '{trimmed}'"),
                });
            }
            return Ok(Some(chosen.unwrap_or(body)));
        } else {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "if-expression requires an 'else {{ ... }}' branch in '{trimmed}'"
                ),
            });
        };

        let open_brace = find_top_level_open_brace(after_kw).ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected '{{' after condition in if-expression '{trimmed}'"),
        })?;
        let cond_str = after_kw[..open_brace].trim();
        let close_brace = find_matching_brace_str(after_kw, open_brace, line)?;
        let body = after_kw[open_brace + 1..close_brace].trim();
        if chosen.is_none() && eval_bool_expr_depth(cond_str, consts, line, depth)? {
            chosen = Some(body);
        }
        rest = after_kw[close_brace + 1..].trim_start();
        if rest.is_empty() {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "if-expression requires an 'else {{ ... }}' branch in '{trimmed}'"
                ),
            });
        }
    }
}

fn find_top_level_open_brace(s: &str) -> Option<usize> {
    let mut paren = 0usize;
    let mut bracket = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            '{' if paren == 0 && bracket == 0 => return Some(idx),
            _ => {}
        }
    }
    None
}

fn find_matching_brace_str(s: &str, open_idx: usize, line: usize) -> Result<usize, DslError> {
    let mut depth = 0usize;
    for (rel, ch) in s[open_idx..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Ok(open_idx + rel);
                }
            }
            _ => {}
        }
    }
    Err(DslError::Parse {
        line,
        message: "unclosed '{' in if-expression".to_owned(),
    })
}

fn extract_vec3_axis(v: Vec3, axis: u8) -> f64 {
    match axis {
        b'x' => v.x,
        b'y' => v.y,
        b'z' => v.z,
        _ => unreachable!(),
    }
}

fn split_call_args(args_str: &str) -> Vec<&str> {
    crate::parser::split_top_level(args_str, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn bind_fn_args(
    name: &str,
    fn_def: &FnDef,
    args_str: &str,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<ConstEnv, DslError> {
    let raw_args = split_call_args(args_str);
    if raw_args.len() > fn_def.params.len() {
        return Err(DslError::Parse {
            line,
            message: format!(
                "function '{name}' accepts at most {} argument(s), found {}",
                fn_def.params.len(),
                raw_args.len()
            ),
        });
    }
    let mut local_consts = consts.clone();
    let eval_fn_arg = |param: &ParamDef,
                       expr: &str,
                       env: &ConstEnv|
     -> Result<ConstVal, DslError> {
        match param.ty.as_ref() {
            Some(TypeSpec::Num) => {
                if eval_vec3_expr_depth(expr, env, line, depth).is_ok() {
                    return Err(DslError::Parse {
                        line,
                        message: format!(
                            "type mismatch for parameter '{}' in fn '{name}': expected 'num', found 'vec3'",
                            param.name
                        ),
                    });
                }
                eval_f64_expr_depth(expr, env, line, depth).map(ConstVal::Scalar)
            }
            Some(TypeSpec::Vec3) => {
                if eval_f64_expr_depth(expr, env, line, depth).is_ok() {
                    return Err(DslError::Parse {
                        line,
                        message: format!(
                            "type mismatch for parameter '{}' in fn '{name}': expected 'vec3', found 'num'",
                            param.name
                        ),
                    });
                }
                eval_vec3_expr_depth(expr, env, line, depth).map(ConstVal::Vec3)
            }
            None | Some(TypeSpec::Any) => {
                if let Ok(v) = eval_vec3_expr_depth(expr, env, line, depth) {
                    Ok(ConstVal::Vec3(v))
                } else {
                    eval_f64_expr_depth(expr, env, line, depth).map(ConstVal::Scalar)
                }
            }
            Some(other) => Err(DslError::Parse {
                line,
                message: format!(
                    "unsupported parameter type '{other}' on '{}' in fn '{name}'",
                    param.name
                ),
            }),
        }
    };

    for (idx, param) in fn_def.params.iter().enumerate() {
        let val = if let Some(arg_expr) = raw_args.get(idx) {
            eval_fn_arg(param, arg_expr, consts)?
        } else if let Some(ref default_expr) = param.default_expr {
            eval_fn_arg(param, default_expr, &local_consts)?
        } else {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "missing required argument '{}' for function '{name}'",
                    param.name
                ),
            });
        };
        local_consts.insert(param.name.clone(), val);
    }
    Ok(local_consts)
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
/// `if ... { ... } else { ... }`, `norm(v)`, `cross(a, b)`, user `fn` calls,
/// `v1 + v2`, `v1 - v2`, unary `-v`, `v * s`, `s * v`, and `v / s`.
pub(crate) fn eval_vec3_expr(
    text: &str,
    consts: &ConstEnv,
    line: usize,
) -> Result<Vec3, DslError> {
    eval_vec3_expr_depth(text, consts, line, 0)
}

fn eval_vec3_expr_depth(
    text: &str,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<Vec3, DslError> {
    if depth > MAX_FN_DEPTH {
        return Err(DslError::Parse {
            line,
            message: format!("formula evaluation exceeded maximum nesting depth ({MAX_FN_DEPTH})"),
        });
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(DslError::Parse {
            line,
            message: "expected 3D vector expression".to_owned(),
        });
    }
    if let Some(branch) = eval_if_expr_branch(trimmed, consts, line, depth)? {
        return eval_vec3_expr_depth(branch, consts, line, depth + 1);
    }
    eval_vec3_add_sub(trimmed, consts, line, depth)
}

fn eval_vec3_add_sub(
    expr: &str,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<Vec3, DslError> {
    let trimmed = expr.trim();
    if let Some((idx, op)) = rfind_top_level_add_sub(trimmed) {
        let lhs = eval_vec3_add_sub(&trimmed[..idx], consts, line, depth)?;
        let rhs = eval_vec3_mul_div(&trimmed[idx + 1..], consts, line, depth)?;
        return Ok(if op == '+' { lhs + rhs } else { lhs - rhs });
    }
    eval_vec3_mul_div(trimmed, consts, line, depth)
}

fn eval_vec3_mul_div(
    expr: &str,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<Vec3, DslError> {
    let trimmed = expr.trim();
    if let Some((idx, op)) = rfind_top_level_mul_div(trimmed) {
        let lhs_str = trimmed[..idx].trim();
        let rhs_str = trimmed[idx + 1..].trim();
        if op == '*' {
            if let Ok(v) = eval_vec3_mul_div(lhs_str, consts, line, depth) {
                let s = eval_f64_expr_depth(rhs_str, consts, line, depth)?;
                return Ok(Vec3::new(v.x * s, v.y * s, v.z * s));
            }
            let s = eval_f64_expr_depth(lhs_str, consts, line, depth)?;
            let v = eval_vec3_primary(rhs_str, consts, line, depth)?;
            return Ok(Vec3::new(v.x * s, v.y * s, v.z * s));
        } else {
            let v = eval_vec3_mul_div(lhs_str, consts, line, depth)?;
            let s = eval_f64_expr_depth(rhs_str, consts, line, depth)?;
            if s == 0.0 {
                return Err(DslError::Parse {
                    line,
                    message: "division by zero in 3D vector expression".to_owned(),
                });
            }
            return Ok(Vec3::new(v.x / s, v.y / s, v.z / s));
        }
    }
    eval_vec3_primary(trimmed, consts, line, depth)
}

fn eval_vec3_primary(
    expr: &str,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<Vec3, DslError> {
    let trimmed = expr.trim();
    if let Some(branch) = eval_if_expr_branch(trimmed, consts, line, depth)? {
        return eval_vec3_expr_depth(branch, consts, line, depth + 1);
    }
    if let Some(rest) = trimmed.strip_prefix('-') {
        let v = eval_vec3_primary(rest, consts, line, depth)?;
        return Ok(Vec3::new(-v.x, -v.y, -v.z));
    }
    if let Some(rest) = trimmed.strip_prefix('+') {
        return eval_vec3_primary(rest, consts, line, depth);
    }
    if let Some((call_name, args_str)) = crate::parser::lexer::split_call_expr(trimmed) {
        if call_name == "norm" {
            let raw_args = split_call_args(args_str);
            if raw_args.len() != 1 {
                return Err(DslError::Parse {
                    line,
                    message: format!(
                        "function 'norm' expects 1 vector argument, found {}",
                        raw_args.len()
                    ),
                });
            }
            let v = eval_vec3_expr_depth(raw_args[0], consts, line, depth)?;
            let len = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
            if len <= 1e-12 {
                return Err(DslError::Parse {
                    line,
                    message: "cannot normalize zero-length 3D vector".to_owned(),
                });
            }
            return Ok(Vec3::new(v.x / len, v.y / len, v.z / len));
        }
        if call_name == "cross" {
            let raw_args = split_call_args(args_str);
            if raw_args.len() != 2 {
                return Err(DslError::Parse {
                    line,
                    message: format!(
                        "function 'cross' expects 2 vector arguments, found {}",
                        raw_args.len()
                    ),
                });
            }
            let a = eval_vec3_expr_depth(raw_args[0], consts, line, depth)?;
            let b = eval_vec3_expr_depth(raw_args[1], consts, line, depth)?;
            return Ok(Vec3::new(
                a.y * b.z - a.z * b.y,
                a.z * b.x - a.x * b.z,
                a.x * b.y - a.y * b.x,
            ));
        }
        if let Some(ConstVal::Fn(fn_def)) = consts.get(call_name) {
            if matches!(fn_def.return_type, Some(TypeSpec::Num)) {
                return Err(DslError::Parse {
                    line,
                    message: format!(
                        "function '{call_name}' returns 'num', cannot be used as 'vec3'"
                    ),
                });
            }
            let local_consts = bind_fn_args(call_name, fn_def, args_str, consts, line, depth)?;
            return eval_vec3_expr_depth(&fn_def.body, &local_consts, line, depth + 1);
        }
    }
    if let Some(val) = eval_const_index_depth(trimmed, consts, line, depth)? {
        return match val {
            ConstVal::Vec3(v) => Ok(v),
            _ => Err(DslError::Parse {
                line,
                message: format!("indexed value '{trimmed}' is not a 3D vector"),
            }),
        };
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
                eval_f64_expr_depth(comps[0].trim(), consts, line, depth)?,
                eval_f64_expr_depth(comps[1].trim(), consts, line, depth)?,
                eval_f64_expr_depth(comps[2].trim(), consts, line, depth)?,
            ));
        }
        return eval_vec3_expr_depth(inner, consts, line, depth);
    }
    let comps = crate::parser::split_top_level(trimmed, ',');
    if comps.len() == 3 {
        return Ok(Vec3::new(
            eval_f64_expr_depth(comps[0].trim(), consts, line, depth)?,
            eval_f64_expr_depth(comps[1].trim(), consts, line, depth)?,
            eval_f64_expr_depth(comps[2].trim(), consts, line, depth)?,
        ));
    }
    Err(DslError::Parse {
        line,
        message: format!("expected 3D vector expression, found '{trimmed}'"),
    })
}

/// Splits a trailing `[index_expr]` suffix from a non-empty base expression.
/// Returns `None` for plain list literals (`[a, b]`) where the base before `[` is empty.
pub(crate) fn split_trailing_index(expr: &str) -> Option<(&str, &str)> {
    let trimmed = expr.trim();
    if !trimmed.ends_with(']') {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut depth = 0usize;
    let mut open_idx = None;
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b']' => depth += 1,
            b'[' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    open_idx = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let open = open_idx?;
    let base = trimmed[..open].trim();
    if base.is_empty() {
        return None;
    }
    let index = trimmed[open + 1..trimmed.len() - 1].trim();
    Some((base, index))
}

/// Evaluates a list index into `0..len`, rejecting non-integer, negative, or out-of-bounds indices.
pub(crate) fn eval_list_index_value(
    idx_expr: &str,
    list_len: usize,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<usize, DslError> {
    let raw = eval_f64_expr_depth(idx_expr, consts, line, depth)?;
    let rounded = raw.round();
    if !raw.is_finite() || (raw - rounded).abs() > 1e-9 {
        return Err(DslError::Parse {
            line,
            message: format!("list index '{idx_expr}' must evaluate to an integer, found {raw}"),
        });
    }
    let idx_i = rounded as i64;
    if idx_i < 0 || (idx_i as usize) >= list_len {
        return Err(DslError::Parse {
            line,
            message: format!(
                "list index {idx_i} out of bounds for list of length {list_len}"
            ),
        });
    }
    Ok(idx_i as usize)
}

/// Evaluates a pure-const index expression (`palette[i]`, `[1, 2][0]`, `grid[i][j]`).
pub(crate) fn eval_const_index(
    expr: &str,
    consts: &ConstEnv,
    line: usize,
) -> Result<Option<ConstVal>, DslError> {
    eval_const_index_depth(expr, consts, line, 0)
}

fn eval_const_index_depth(
    expr: &str,
    consts: &ConstEnv,
    line: usize,
    depth: usize,
) -> Result<Option<ConstVal>, DslError> {
    let Some((base, idx_expr)) = split_trailing_index(expr) else {
        return Ok(None);
    };
    let list = eval_const_list_expr(base, consts, line)?;
    let idx = eval_list_index_value(idx_expr, list.len(), consts, line, depth)?;
    Ok(Some(list[idx].clone()))
}

/// Evaluates a pure-const list expression if `expr` is a list literal, list constant, or indexed list.
pub(crate) fn try_eval_const_list(
    expr: &str,
    consts: &ConstEnv,
    line: usize,
) -> Result<Option<Vec<ConstVal>>, DslError> {
    let trimmed = expr.trim();
    if let Some(branch) = eval_if_expr_branch(trimmed, consts, line, 0)? {
        return try_eval_const_list(branch, consts, line);
    }
    if split_trailing_index(trimmed).is_some() {
        if let Some(ConstVal::List(items)) = eval_const_index_depth(trimmed, consts, line, 0)? {
            return Ok(Some(items));
        }
        return Ok(None);
    }
    if let Some(ConstVal::List(items)) = consts.get(trimmed) {
        return Ok(Some(items.clone()));
    }
    if (trimmed.starts_with('[') && trimmed.ends_with(']')) || is_list_namespace_call(trimmed) {
        return eval_const_list_expr(trimmed, consts, line).map(Some);
    }
    Ok(None)
}

pub(crate) const MAX_LIST_LEN: usize = 4096;

/// Returns `true` if `expr` is a `list.<op>(...)` call (excluding `list.len(...)` which returns a scalar).
pub(crate) fn is_list_namespace_call(expr: &str) -> bool {
    let t = expr.trim();
    t.ends_with(')')
        && (t.starts_with("list.rev(")
            || t.starts_with("list.slice(")
            || t.starts_with("list.range(")
            || t.starts_with("list.fill("))
}

/// Evaluates `list.range(start, end [, step])` into a scalar list.
pub(crate) fn eval_list_range(
    args_str: &str,
    consts: &ConstEnv,
    line: usize,
) -> Result<Vec<ConstVal>, DslError> {
    let args = split_call_args(args_str);
    if !(2..=3).contains(&args.len()) {
        return Err(DslError::Parse {
            line,
            message: format!(
                "list.range(start, end [, step]) expects 2 or 3 arguments, found {}",
                args.len()
            ),
        });
    }
    let start = eval_f64_expr(args[0], consts, line)?;
    let end = eval_f64_expr(args[1], consts, line)?;
    let step = if args.len() == 3 {
        eval_f64_expr(args[2], consts, line)?
    } else {
        1.0
    };
    if !step.is_finite() || step == 0.0 {
        return Err(DslError::Parse {
            line,
            message: "list.range(...) step must be finite and non-zero".to_owned(),
        });
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    loop {
        let cur = start + (i as f64) * step;
        let in_bounds = if step > 0.0 { cur < end - 1e-12 } else { cur > end + 1e-12 };
        if !in_bounds {
            break;
        }
        if out.len() >= MAX_LIST_LEN {
            return Err(DslError::Parse {
                line,
                message: format!("list.range(...) exceeded compile-time cap ({MAX_LIST_LEN})"),
            });
        }
        out.push(ConstVal::Scalar(cur));
        i += 1;
    }
    Ok(out)
}

/// Applies `list.slice(items, start [, end])` bounds-checked slicing.
pub(crate) fn apply_list_slice(
    items: Vec<ConstVal>,
    start_expr: &str,
    end_expr: Option<&str>,
    consts: &ConstEnv,
    line: usize,
) -> Result<Vec<ConstVal>, DslError> {
    let len = items.len();
    let start_raw = eval_f64_expr(start_expr, consts, line)?;
    if !start_raw.is_finite() || (start_raw - start_raw.round()).abs() > 1e-9 {
        return Err(DslError::Parse {
            line,
            message: format!("list.slice start '{start_expr}' must be an integer"),
        });
    }
    let start_i = start_raw.round() as i64;
    let end_i = match end_expr {
        Some(e) => {
            let end_raw = eval_f64_expr(e, consts, line)?;
            if !end_raw.is_finite() || (end_raw - end_raw.round()).abs() > 1e-9 {
                return Err(DslError::Parse {
                    line,
                    message: format!("list.slice end '{e}' must be an integer"),
                });
            }
            end_raw.round() as i64
        }
        None => len as i64,
    };
    if start_i < 0 || end_i < start_i || (end_i as usize) > len {
        return Err(DslError::Parse {
            line,
            message: format!(
                "list.slice bounds {start_i}..{end_i} out of range for list of length {len}"
            ),
        });
    }
    Ok(items[start_i as usize..end_i as usize].to_vec())
}

/// Evaluates the count argument of `list.fill(val, n)` with compile-time bounds validation.
pub(crate) fn eval_list_fill_count(
    count_expr: &str,
    consts: &ConstEnv,
    line: usize,
) -> Result<usize, DslError> {
    let raw = eval_f64_expr(count_expr, consts, line)?;
    if !raw.is_finite() || (raw - raw.round()).abs() > 1e-9 {
        return Err(DslError::Parse {
            line,
            message: format!("list.fill count '{count_expr}' must be an integer"),
        });
    }
    let n = raw.round() as i64;
    if n < 0 || (n as usize) > MAX_LIST_LEN {
        return Err(DslError::Parse {
            line,
            message: format!("list.fill count {n} must be in 0..={MAX_LIST_LEN}"),
        });
    }
    Ok(n as usize)
}

/// Evaluates a pure-const list expression (`[a, ...b, c]`, `list.*(...)`, list constant, or indexed list).
pub(crate) fn eval_const_list_expr(
    expr: &str,
    consts: &ConstEnv,
    line: usize,
) -> Result<Vec<ConstVal>, DslError> {
    let trimmed = expr.trim();
    if let Some(branch) = eval_if_expr_branch(trimmed, consts, line, 0)? {
        return eval_const_list_expr(branch, consts, line);
    }
    if let Some(inner) = trimmed.strip_prefix("list.rev(").and_then(|s| s.strip_suffix(')')) {
        let mut items = eval_const_list_expr(inner, consts, line)?;
        items.reverse();
        return Ok(items);
    }
    if let Some(inner) = trimmed.strip_prefix("list.slice(").and_then(|s| s.strip_suffix(')')) {
        let args = split_call_args(inner);
        if !(2..=3).contains(&args.len()) {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "list.slice(xs, start [, end]) expects 2 or 3 arguments, found {}",
                    args.len()
                ),
            });
        }
        let items = eval_const_list_expr(args[0], consts, line)?;
        return apply_list_slice(items, args[1], args.get(2).copied(), consts, line);
    }
    if let Some(inner) = trimmed.strip_prefix("list.range(").and_then(|s| s.strip_suffix(')')) {
        return eval_list_range(inner, consts, line);
    }
    if let Some(inner) = trimmed.strip_prefix("list.fill(").and_then(|s| s.strip_suffix(')')) {
        let args = split_call_args(inner);
        if args.len() != 2 {
            return Err(DslError::Parse {
                line,
                message: format!("list.fill(val, n) expects 2 arguments, found {}", args.len()),
            });
        }
        let val = eval_pure_const_elem(args[0], consts, line)?;
        let n = eval_list_fill_count(args[1], consts, line)?;
        return Ok(vec![val; n]);
    }
    if let Some(val) = eval_const_index_depth(trimmed, consts, line, 0)? {
        return match val {
            ConstVal::List(items) => Ok(items),
            _ => Err(DslError::Parse {
                line,
                message: format!("indexed value '{trimmed}' is not a list"),
            }),
        };
    }
    if let Some(val) = consts.get(trimmed) {
        return match val {
            ConstVal::List(items) => Ok(items.clone()),
            _ => Err(DslError::Parse {
                line,
                message: format!("constant '{trimmed}' is not a list"),
            }),
        };
    }
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| DslError::Parse {
            line,
            message: format!("expected list expression '[...]', found '{trimmed}'"),
        })?;
    let mut items = Vec::new();
    for raw in crate::parser::split_top_level(inner, ',') {
        let elem = raw.trim();
        if elem.is_empty() {
            continue;
        }
        if let Some(spread_expr) = elem.strip_prefix("...") {
            let spread_items = eval_const_list_expr(spread_expr.trim(), consts, line)?;
            items.extend(spread_items);
        } else {
            items.push(eval_pure_const_elem(elem, consts, line)?);
        }
    }
    Ok(items)
}

fn eval_pure_const_elem(
    expr: &str,
    consts: &ConstEnv,
    line: usize,
) -> Result<ConstVal, DslError> {
    let trimmed = expr.trim();
    if let Some(branch) = eval_if_expr_branch(trimmed, consts, line, 0)? {
        return eval_pure_const_elem(branch, consts, line);
    }
    if let Some(val) = eval_const_index_depth(trimmed, consts, line, 0)? {
        return Ok(val);
    }
    if let Some(val) = consts.get(trimmed) {
        return Ok(val.clone());
    }
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        return Ok(ConstVal::List(eval_const_list_expr(trimmed, consts, line)?));
    }
    if trimmed.starts_with("rgb(")
        || trimmed.starts_with("rgba(")
        || trimmed.starts_with("hsv(")
        || trimmed.starts_with("hsva(")
        || trimmed.starts_with("hex(")
    {
        return Ok(ConstVal::Color(crate::parser::color::parse_color(
            trimmed, line, consts,
        )?));
    }
    if crate::parser::expr::is_trajectory_ctor(trimmed) {
        return crate::parser::expr::parse_trajectory_expr(trimmed, line, consts)
            .map(ConstVal::Trajectory);
    }
    if crate::parser::expr::is_sdf_ctor(trimmed) {
        return crate::parser::expr::parse_sdf_expr(trimmed, line, consts).map(ConstVal::Sdf);
    }
    if let Ok(v) = eval_vec3_expr(trimmed, consts, line) {
        return Ok(ConstVal::Vec3(v));
    }
    eval_f64_expr(trimmed, consts, line).map(ConstVal::Scalar)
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
