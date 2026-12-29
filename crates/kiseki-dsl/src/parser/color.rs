//! Color, scalar, and 3D vector value parsers for `.dmk` v0.2.

use kiseki_ir::{ColorCycle, Vec3};

use crate::error::DslError;
use crate::parser::const_expr::{
    ConstEnv, ConstVal, eval_const_index, eval_f64_expr, eval_vec3_expr,
};
use crate::parser::lexer::{split_top_level, strip_call};
use crate::parser::shot::parse_cycle_ctor;

/// Parses a 3D vector expression (`(x, y, z)`, `let` vector constant, or `v1 + v2`, `v * s`, `-v`).
pub(crate) fn parse_vec3(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<Vec3, DslError> {
    eval_vec3_expr(text, consts, line)
}

/// Parses either a static color constructor/constant or `cycle([c1, c2, ...], freq: <hz> [, mode: smooth|step])`.
pub(crate) fn parse_color_or_cycle(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<([f32; 4], Option<ColorCycle>), DslError> {
    let trimmed = text.trim();
    if let Some(inner) = strip_call(trimmed, "cycle") {
        let cycle = parse_cycle_ctor(inner, line, consts)?;
        return Ok((cycle.colors[0], Some(cycle)));
    }
    Ok((parse_color(trimmed, line, consts)?, None))
}

/// Parses an explicit color constructor (`rgb`, `rgba`, `hsv`, `hsva`, `hex`) or `let` color constant.
pub(crate) fn parse_color(
    text: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<[f32; 4], DslError> {
    let trimmed = text.trim();
    if let Some(val) = eval_const_index(trimmed, consts, line)? {
        return match val {
            ConstVal::Color(rgba) => Ok(rgba),
            _ => Err(DslError::Parse {
                line,
                message: format!("indexed value '{trimmed}' is not a color"),
            }),
        };
    }
    if let Some(val) = consts.get(trimmed) {
        return match val {
            ConstVal::Color(rgba) => Ok(*rgba),
            _ => Err(DslError::Parse {
                line,
                message: format!("constant '{trimmed}' is not a color"),
            }),
        };
    }
    if let Some(inner) = strip_call(trimmed, "rgb") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 3 {
            return Err(DslError::Parse {
                line,
                message: format!("rgb(...) requires 3 u8 channels (r, g, b), found '{trimmed}'"),
            });
        }
        return Ok([
            parse_u8_channel(comps[0].trim(), line, consts)?,
            parse_u8_channel(comps[1].trim(), line, consts)?,
            parse_u8_channel(comps[2].trim(), line, consts)?,
            1.0,
        ]);
    }
    if let Some(inner) = strip_call(trimmed, "rgba") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 4 {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "rgba(...) requires 3 u8 RGB channels + alpha (r, g, b, a), found '{trimmed}'"
                ),
            });
        }
        let a = parse_f32(comps[3].trim(), line, consts)?;
        if !(0.0..=1.0).contains(&a) {
            return Err(DslError::Parse {
                line,
                message: format!("rgba(...) alpha must be in 0.0..=1.0, found '{a}'"),
            });
        }
        return Ok([
            parse_u8_channel(comps[0].trim(), line, consts)?,
            parse_u8_channel(comps[1].trim(), line, consts)?,
            parse_u8_channel(comps[2].trim(), line, consts)?,
            a,
        ]);
    }
    if let Some(inner) = strip_call(trimmed, "hsv") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 3 {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "hsv(...) requires 3 arguments (h_deg, s, v), found '{trimmed}'"
                ),
            });
        }
        let h = parse_f64(comps[0].trim(), line, consts)?;
        let s = parse_unit_f32(comps[1].trim(), "hsv saturation", line, consts)?;
        let v = parse_unit_f32(comps[2].trim(), "hsv value", line, consts)?;
        let [r, g, b] = hsv_to_rgb(h, s, v);
        return Ok([r, g, b, 1.0]);
    }
    if let Some(inner) = strip_call(trimmed, "hsva") {
        let comps = split_top_level(inner, ',');
        if comps.len() != 4 {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "hsva(...) requires 4 arguments (h_deg, s, v, a), found '{trimmed}'"
                ),
            });
        }
        let h = parse_f64(comps[0].trim(), line, consts)?;
        let s = parse_unit_f32(comps[1].trim(), "hsva saturation", line, consts)?;
        let v = parse_unit_f32(comps[2].trim(), "hsva value", line, consts)?;
        let a = parse_unit_f32(comps[3].trim(), "hsva alpha", line, consts)?;
        let [r, g, b] = hsv_to_rgb(h, s, v);
        return Ok([r, g, b, a]);
    }
    if let Some(inner) = strip_call(trimmed, "hex") {
        let raw = inner.trim().trim_matches('"');
        let Some(hex_digits) = raw.strip_prefix('#') else {
            return Err(DslError::Parse {
                line,
                message: format!(
                    "hex(...) expects '\"#RRGGBB\"' or '\"#RRGGBBAA\"', found '{trimmed}'"
                ),
            });
        };
        let bytes = hex_digits.as_bytes();
        let parse_pair = |hi: u8, lo: u8| -> Result<f32, DslError> {
            let buf = [hi, lo];
            let pair = std::str::from_utf8(&buf).unwrap_or("");
            let v = u8::from_str_radix(pair, 16).map_err(|_| DslError::Parse {
                line,
                message: format!("invalid hex color literal '{trimmed}'"),
            })?;
            Ok(f32::from(v) / 255.0)
        };
        return match bytes.len() {
            6 => Ok([
                parse_pair(bytes[0], bytes[1])?,
                parse_pair(bytes[2], bytes[3])?,
                parse_pair(bytes[4], bytes[5])?,
                1.0,
            ]),
            8 => Ok([
                parse_pair(bytes[0], bytes[1])?,
                parse_pair(bytes[2], bytes[3])?,
                parse_pair(bytes[4], bytes[5])?,
                parse_pair(bytes[6], bytes[7])?,
            ]),
            _ => Err(DslError::Parse {
                line,
                message: format!(
                    "hex(...) expects 6 or 8 hex digits ('\"#RRGGBB\"' or '\"#RRGGBBAA\"'), found '{trimmed}'"
                ),
            }),
        };
    }

    Err(DslError::Parse {
        line,
        message: format!(
            "expected explicit color constructor 'rgb(r, g, b)', 'rgba(r, g, b, a)', 'hsv(h, s, v)', 'hsva(h, s, v, a)', 'hex(\"#RRGGBB[AA]\")', or 'cycle(...)', found '{trimmed}'"
        ),
    })
}

fn parse_unit_f32(
    text: &str,
    label: &str,
    line: usize,
    consts: &ConstEnv,
) -> Result<f32, DslError> {
    let v = parse_f32(text, line, consts)?;
    if !(0.0..=1.0).contains(&v) {
        return Err(DslError::Parse {
            line,
            message: format!("{label} must be in 0.0..=1.0, found '{v}'"),
        });
    }
    Ok(v)
}

fn hsv_to_rgb(h_deg: f64, s: f32, v: f32) -> [f32; 3] {
    let h = h_deg.rem_euclid(360.0) as f32;
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [r1 + m, g1 + m, b1 + m]
}

fn parse_u8_channel(text: &str, line: usize, consts: &ConstEnv) -> Result<f32, DslError> {
    let raw = parse_u32(text, line, consts)?;
    if raw > 255 {
        return Err(DslError::Parse {
            line,
            message: format!("RGB color channel must be in 0..=255, found '{raw}'"),
        });
    }
    Ok((raw as f32) / 255.0)
}

pub(crate) fn parse_f64(text: &str, line: usize, consts: &ConstEnv) -> Result<f64, DslError> {
    eval_f64_expr(text, consts, line)
}

pub(crate) fn parse_f32(text: &str, line: usize, consts: &ConstEnv) -> Result<f32, DslError> {
    let val = eval_f64_expr(text, consts, line)? as f32;
    if !val.is_finite() {
        return Err(DslError::Parse {
            line,
            message: format!("non-finite f32 expression '{text}'"),
        });
    }
    Ok(val)
}

pub(crate) fn parse_u32(text: &str, line: usize, consts: &ConstEnv) -> Result<u32, DslError> {
    if let Ok(v) = text.trim().parse::<u32>() {
        return Ok(v);
    }
    let val = eval_f64_expr(text, consts, line)?;
    if !val.is_finite() || val < 0.0 || val > f64::from(u32::MAX) || (val - val.round()).abs() > 1e-9
    {
        return Err(DslError::Parse {
            line,
            message: format!("expected non-negative integer u32 expression, got '{text}'"),
        });
    }
    Ok(val.round() as u32)
}
