//! Binary codecs for `.kir` manifests, color cycles, trigger rules, and trigger patches.

use crate::error::IrError;
use crate::math::Vec3;
use crate::program::codec_primitives::{
    ByteCursor, write_f32, write_f64, write_string, write_u32, write_vec3,
};
use crate::program::{
    AppearancePatch, BindingEntry, BindingKind, BindingManifest, ColorCycle, ColorCycleMode,
    LifecycleAction, ProximityKind, TagFilter, TriggerPatch, TriggerRule,
};

pub(crate) fn encode_color_cycle(out: &mut Vec<u8>, cycle: &ColorCycle) -> Result<(), IrError> {
    if !(2..=4).contains(&cycle.count) || !cycle.freq_hz.is_finite() || cycle.freq_hz <= 0.0 {
        return Err(IrError::InvalidBytecode {
            reason: "ColorCycle requires 2..=4 colors and finite freq_hz > 0",
        });
    }
    out.push(cycle.count);
    out.push(cycle.mode as u8);
    write_f32(out, cycle.freq_hz);
    for c in &cycle.colors[..cycle.count as usize] {
        for &ch in c {
            write_f32(out, ch);
        }
    }
    Ok(())
}

pub(crate) fn decode_color_cycle(cursor: &mut ByteCursor<'_>) -> Result<ColorCycle, IrError> {
    let count = cursor.read_u8()?;
    let mode = ColorCycleMode::from_tag(cursor.read_u8()?)?;
    let freq_hz = cursor.read_f32()?;
    if !(2..=4).contains(&count) || !freq_hz.is_finite() || freq_hz <= 0.0 {
        return Err(IrError::InvalidBytecode {
            reason: "decoded ColorCycle has invalid count or freq_hz",
        });
    }
    let mut colors = [[1.0_f32; 4]; 4];
    for c in &mut colors[..count as usize] {
        *c = [
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
        ];
    }
    Ok(ColorCycle {
        colors,
        count,
        freq_hz,
        mode,
    })
}

pub(crate) fn encode_trigger_rule(out: &mut Vec<u8>, rule: &TriggerRule) -> Result<(), IrError> {
    match rule {
        TriggerRule::WallReflect {
            restitution,
            max_bounces,
        } => {
            if !restitution.is_finite() || *restitution < 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "WallReflect restitution must be finite and >= 0",
                });
            }
            out.push(0);
            write_f64(out, *restitution);
            out.extend_from_slice(&max_bounces.to_le_bytes());
        }
        TriggerRule::Homing {
            at_local_t,
            target_tag,
            speed,
        } => {
            if !at_local_t.is_finite() || *at_local_t < 0.0 || !speed.is_finite() || *speed <= 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "Homing at_local_t must be >= 0 and speed > 0",
                });
            }
            out.push(1);
            write_f64(out, *at_local_t);
            write_string(out, target_tag)?;
            write_f64(out, *speed);
        }
        TriggerRule::Proximity {
            kind,
            filter,
            radius,
            patch,
        } => {
            if !radius.is_finite() || *radius <= 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "Proximity radius must be finite and > 0",
                });
            }
            out.push(2);
            out.push(*kind as u8);
            encode_string_list(out, &filter.include)?;
            encode_string_list(out, &filter.exclude)?;
            write_f64(out, *radius);
            encode_trigger_patch(out, patch)?;
        }
        TriggerRule::TimedPatch { at_local_t, patch } => {
            if !at_local_t.is_finite() || *at_local_t <= 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "TimedPatch at_local_t must be finite and > 0",
                });
            }
            out.push(3);
            write_f64(out, *at_local_t);
            encode_trigger_patch(out, patch)?;
        }
    }
    Ok(())
}

pub(crate) fn decode_trigger_rule(cursor: &mut ByteCursor<'_>) -> Result<TriggerRule, IrError> {
    match cursor.read_u8()? {
        0 => {
            let restitution = cursor.read_f64()?;
            let max_bounces = cursor.read_u32()?;
            if !restitution.is_finite() || restitution < 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded WallReflect restitution is invalid",
                });
            }
            Ok(TriggerRule::WallReflect {
                restitution,
                max_bounces,
            })
        }
        1 => {
            let at_local_t = cursor.read_f64()?;
            let target_tag = cursor.read_string()?;
            let speed = cursor.read_f64()?;
            if !at_local_t.is_finite() || at_local_t < 0.0 || !speed.is_finite() || speed <= 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Homing parameters are invalid",
                });
            }
            Ok(TriggerRule::Homing {
                at_local_t,
                target_tag,
                speed,
            })
        }
        2 => {
            let kind = ProximityKind::from_tag(cursor.read_u8()?)?;
            let include = decode_string_list(cursor)?;
            let exclude = decode_string_list(cursor)?;
            let radius = cursor.read_f64()?;
            if !radius.is_finite() || radius <= 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Proximity radius is invalid",
                });
            }
            let patch = decode_trigger_patch(cursor)?;
            Ok(TriggerRule::Proximity {
                kind,
                filter: TagFilter { include, exclude },
                radius,
                patch,
            })
        }
        3 => {
            let at_local_t = cursor.read_f64()?;
            if !at_local_t.is_finite() || at_local_t <= 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded TimedPatch at_local_t is invalid",
                });
            }
            let patch = decode_trigger_patch(cursor)?;
            Ok(TriggerRule::TimedPatch { at_local_t, patch })
        }
        _ => Err(IrError::InvalidBytecode {
            reason: "unknown TriggerRule tag",
        }),
    }
}

pub(crate) fn encode_trigger_patch(out: &mut Vec<u8>, patch: &TriggerPatch) -> Result<(), IrError> {
    write_opt_f64(
        out,
        patch.speed_scale,
        |s| s.is_finite() && s >= 0.0,
        "TriggerPatch speed_scale must be finite and >= 0",
    )?;
    write_opt_f64(
        out,
        patch.set_speed,
        |s| s.is_finite() && s >= 0.0,
        "TriggerPatch set_speed must be finite and >= 0",
    )?;
    write_opt_f64(
        out,
        patch.turn_yaw_rad,
        f64::is_finite,
        "TriggerPatch turn_yaw_rad must be finite",
    )?;
    write_opt_f64(
        out,
        patch.turn_pitch_rad,
        f64::is_finite,
        "TriggerPatch turn_pitch_rad must be finite",
    )?;
    write_opt_f64(
        out,
        patch.angular_scale,
        f64::is_finite,
        "TriggerPatch angular_scale must be finite",
    )?;
    write_opt_f64(
        out,
        patch.angular_velocity_rad,
        f64::is_finite,
        "TriggerPatch angular_velocity_rad must be finite",
    )?;
    write_opt_vec3(
        out,
        patch.acceleration,
        "TriggerPatch acceleration must be finite",
    )?;
    encode_appearance_patch(out, &patch.appearance)?;
    match patch.emissive {
        Some(em) => {
            out.push(1);
            write_f32(out, em);
        }
        None => out.push(0),
    }
    let mut lifecycle_byte = patch.lifecycle as u8;
    if patch.scale.is_some() {
        lifecycle_byte |= 0x40;
    }
    if patch.scale_rate.is_some() {
        lifecycle_byte |= 0x80;
    }
    out.push(lifecycle_byte);
    if let Some(sc) = patch.scale {
        if !sc.is_finite() || sc <= 0.0 {
            return Err(IrError::InvalidBytecode {
                reason: "TriggerPatch scale must be finite and > 0",
            });
        }
        write_f32(out, sc);
    }
    if let Some(sr) = patch.scale_rate {
        if !sr.is_finite() {
            return Err(IrError::InvalidBytecode {
                reason: "TriggerPatch scale_rate must be finite",
            });
        }
        write_f32(out, sr);
    }
    Ok(())
}

pub(crate) fn decode_trigger_patch(cursor: &mut ByteCursor<'_>) -> Result<TriggerPatch, IrError> {
    let speed_scale = read_opt_f64(
        cursor,
        |s| s.is_finite() && s >= 0.0,
        "decoded TriggerPatch speed_scale is invalid",
        "invalid TriggerPatch speed_scale flag",
    )?;
    let set_speed = read_opt_f64(
        cursor,
        |s| s.is_finite() && s >= 0.0,
        "decoded TriggerPatch set_speed is invalid",
        "invalid TriggerPatch set_speed flag",
    )?;
    let turn_yaw_rad = read_opt_f64(
        cursor,
        f64::is_finite,
        "decoded TriggerPatch turn_yaw_rad is non-finite",
        "invalid TriggerPatch turn_yaw_rad flag",
    )?;
    let turn_pitch_rad = read_opt_f64(
        cursor,
        f64::is_finite,
        "decoded TriggerPatch turn_pitch_rad is non-finite",
        "invalid TriggerPatch turn_pitch_rad flag",
    )?;
    let angular_scale = read_opt_f64(
        cursor,
        f64::is_finite,
        "decoded TriggerPatch angular_scale is non-finite",
        "invalid TriggerPatch angular_scale flag",
    )?;
    let angular_velocity_rad = read_opt_f64(
        cursor,
        f64::is_finite,
        "decoded TriggerPatch angular_velocity_rad is non-finite",
        "invalid TriggerPatch angular_velocity_rad flag",
    )?;
    let acceleration = read_opt_vec3(
        cursor,
        "decoded TriggerPatch acceleration is non-finite",
        "invalid TriggerPatch acceleration flag",
    )?;
    let appearance = decode_appearance_patch(cursor)?;
    let emissive = match cursor.read_u8()? {
        0 => None,
        1 => Some(cursor.read_f32()?),
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "invalid TriggerPatch emissive flag",
            });
        }
    };
    let lifecycle_byte = cursor.read_u8()?;
    let lifecycle = LifecycleAction::from_tag(lifecycle_byte & 0x3F)?;
    let scale = if (lifecycle_byte & 0x40) != 0 {
        let sc = cursor.read_f32()?;
        if !sc.is_finite() || sc <= 0.0 {
            return Err(IrError::InvalidBytecode {
                reason: "decoded TriggerPatch scale is non-finite or <= 0",
            });
        }
        Some(sc)
    } else {
        None
    };
    let scale_rate = if (lifecycle_byte & 0x80) != 0 {
        let sr = cursor.read_f32()?;
        if !sr.is_finite() {
            return Err(IrError::InvalidBytecode {
                reason: "decoded TriggerPatch scale_rate is non-finite",
            });
        }
        Some(sr)
    } else {
        None
    };
    Ok(TriggerPatch {
        speed_scale,
        set_speed,
        turn_yaw_rad,
        turn_pitch_rad,
        angular_scale,
        angular_velocity_rad,
        acceleration,
        appearance,
        emissive,
        scale,
        scale_rate,
        lifecycle,
    })
}

pub(crate) fn encode_manifest(
    out: &mut Vec<u8>,
    manifest: &BindingManifest,
) -> Result<(), IrError> {
    write_u32(out, manifest.bindings.len())?;
    for entry in &manifest.bindings {
        if !entry.required && entry.default_value.is_none() {
            return Err(IrError::InvalidBytecode {
                reason: "optional binding entry must declare an explicit deterministic default",
            });
        }
        out.push(entry.kind as u8);
        write_string(out, &entry.symbol)?;
        out.push(u8::from(entry.required));
        write_opt_f64(
            out,
            entry.default_value,
            f64::is_finite,
            "binding default value must be finite",
        )?;
    }
    encode_string_list(out, &manifest.required_tags)
}

pub(crate) fn decode_manifest(cursor: &mut ByteCursor<'_>) -> Result<BindingManifest, IrError> {
    let binding_count = cursor.read_u32()? as usize;
    let mut bindings = Vec::with_capacity(binding_count);
    for _ in 0..binding_count {
        bindings.push(decode_binding_entry(cursor)?);
    }
    let required_tags = decode_string_list(cursor)?;
    Ok(BindingManifest {
        bindings,
        required_tags,
    })
}

fn decode_binding_entry(cursor: &mut ByteCursor<'_>) -> Result<BindingEntry, IrError> {
    let kind = match cursor.read_u8()? {
        0 => BindingKind::Anchor,
        1 => BindingKind::Asset,
        2 => BindingKind::Material,
        3 => BindingKind::Parameter,
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "unknown BindingKind opcode",
            });
        }
    };
    let symbol = cursor.read_string()?;
    let required = match cursor.read_u8()? {
        0 => false,
        1 => true,
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "invalid BindingEntry required flag",
            });
        }
    };
    let default_value = read_opt_f64(
        cursor,
        f64::is_finite,
        "decoded binding default value is non-finite",
        "invalid BindingEntry default tag",
    )?;
    if !required && default_value.is_none() {
        return Err(IrError::InvalidBytecode {
            reason: "decoded optional binding is missing an explicit default",
        });
    }
    Ok(BindingEntry {
        kind,
        symbol,
        required,
        default_value,
    })
}

fn encode_appearance_patch(out: &mut Vec<u8>, patch: &AppearancePatch) -> Result<(), IrError> {
    match *patch {
        AppearancePatch::Keep => out.push(0),
        AppearancePatch::SetColor(c) => {
            out.push(1);
            for ch in c {
                write_f32(out, ch);
            }
        }
        AppearancePatch::SetCycle(cycle) => {
            out.push(2);
            encode_color_cycle(out, &cycle)?;
        }
        AppearancePatch::RestoreBase => out.push(3),
    }
    Ok(())
}

fn decode_appearance_patch(cursor: &mut ByteCursor<'_>) -> Result<AppearancePatch, IrError> {
    match cursor.read_u8()? {
        0 => Ok(AppearancePatch::Keep),
        1 => Ok(AppearancePatch::SetColor([
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
        ])),
        2 => Ok(AppearancePatch::SetCycle(decode_color_cycle(cursor)?)),
        3 => Ok(AppearancePatch::RestoreBase),
        _ => Err(IrError::InvalidBytecode {
            reason: "unknown AppearancePatch tag",
        }),
    }
}

fn encode_string_list(out: &mut Vec<u8>, items: &[String]) -> Result<(), IrError> {
    write_u32(out, items.len())?;
    for item in items {
        write_string(out, item)?;
    }
    Ok(())
}

fn decode_string_list(cursor: &mut ByteCursor<'_>) -> Result<Vec<String>, IrError> {
    let count = cursor.read_u32()? as usize;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(cursor.read_string()?);
    }
    Ok(items)
}

fn write_opt_f64(
    out: &mut Vec<u8>,
    value: Option<f64>,
    valid: impl FnOnce(f64) -> bool,
    err_reason: &'static str,
) -> Result<(), IrError> {
    match value {
        Some(v) => {
            if !valid(v) {
                return Err(IrError::InvalidBytecode { reason: err_reason });
            }
            out.push(1);
            write_f64(out, v);
        }
        None => out.push(0),
    }
    Ok(())
}

fn read_opt_f64(
    cursor: &mut ByteCursor<'_>,
    valid: impl FnOnce(f64) -> bool,
    invalid_val: &'static str,
    invalid_flag: &'static str,
) -> Result<Option<f64>, IrError> {
    match cursor.read_u8()? {
        0 => Ok(None),
        1 => {
            let v = cursor.read_f64()?;
            if !valid(v) {
                return Err(IrError::InvalidBytecode {
                    reason: invalid_val,
                });
            }
            Ok(Some(v))
        }
        _ => Err(IrError::InvalidBytecode {
            reason: invalid_flag,
        }),
    }
}

fn write_opt_vec3(
    out: &mut Vec<u8>,
    value: Option<Vec3>,
    err_reason: &'static str,
) -> Result<(), IrError> {
    match value {
        Some(v) => {
            if !v.is_finite() {
                return Err(IrError::InvalidBytecode { reason: err_reason });
            }
            out.push(1);
            write_vec3(out, v);
        }
        None => out.push(0),
    }
    Ok(())
}

fn read_opt_vec3(
    cursor: &mut ByteCursor<'_>,
    invalid_val: &'static str,
    invalid_flag: &'static str,
) -> Result<Option<Vec3>, IrError> {
    match cursor.read_u8()? {
        0 => Ok(None),
        1 => {
            let v = cursor.read_vec3()?;
            if !v.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: invalid_val,
                });
            }
            Ok(Some(v))
        }
        _ => Err(IrError::InvalidBytecode {
            reason: invalid_flag,
        }),
    }
}
