//! Little-endian binary codec for parametric [`EmitOp`] and [`SpawnPattern`] trailers.

use crate::error::IrError;
use crate::program::codec_primitives::{ByteCursor, write_f64, write_u32, write_vec3};
use crate::program::emit::{BranchSegment, BurstTrigger, EmitBranch, EmitOp, SpawnPattern};

pub(crate) fn encode_emit_ops_section(
    payload: &mut Vec<u8>,
    emit_ops: &[EmitOp],
    burst_ops: &[EmitOp],
    template_count: usize,
) -> Result<(), IrError> {
    write_u32(payload, burst_ops.len())?;
    for op in burst_ops {
        encode_emit_op(payload, op, template_count, burst_ops.len())?;
    }
    write_u32(payload, emit_ops.len())?;
    for op in emit_ops {
        encode_emit_op(payload, op, template_count, burst_ops.len())?;
    }
    Ok(())
}

pub(crate) fn decode_emit_ops_section(
    cursor: &mut ByteCursor<'_>,
    template_count: usize,
) -> Result<(Vec<EmitOp>, Vec<EmitOp>), IrError> {
    let burst_count = cursor.read_u32()? as usize;
    let mut burst_ops = Vec::with_capacity(burst_count);
    for _ in 0..burst_count {
        burst_ops.push(decode_emit_op(cursor, template_count, burst_count)?);
    }
    let root_count = cursor.read_u32()? as usize;
    let mut emit_ops = Vec::with_capacity(root_count);
    for _ in 0..root_count {
        emit_ops.push(decode_emit_op(cursor, template_count, burst_count)?);
    }
    Ok((emit_ops, burst_ops))
}

fn encode_emit_op(
    payload: &mut Vec<u8>,
    op: &EmitOp,
    template_count: usize,
    burst_op_count: usize,
) -> Result<(), IrError> {
    if op.count == 0 || op.wave_count == 0 || op.branches.is_empty() {
        return Err(IrError::InvalidBytecode {
            reason: "EmitOp requires count >= 1, wave_count >= 1, and non-empty branches",
        });
    }
    if !op.t_start.is_finite() || !op.wave_dt.is_finite() || !op.phase_step_deg.is_finite() {
        return Err(IrError::InvalidBytecode {
            reason: "EmitOp timing or phase parameter is non-finite",
        });
    }
    encode_spawn_pattern(payload, &op.pattern)?;
    payload.extend_from_slice(&op.count.to_le_bytes());
    payload.extend_from_slice(&op.wave_count.to_le_bytes());
    write_f64(payload, op.t_start);
    write_f64(payload, op.wave_dt);
    write_f64(payload, op.phase_step_deg);
    payload.extend_from_slice(&op.collision_group.to_le_bytes());
    payload.extend_from_slice(&op.collision_mask.to_le_bytes());
    write_u32(payload, op.branches.len())?;
    for branch in &op.branches {
        if branch.segments.is_empty() {
            return Err(IrError::InvalidBytecode {
                reason: "EmitBranch requires at least one segment",
            });
        }
        write_u32(payload, branch.segments.len())?;
        for seg in &branch.segments {
            if (seg.template_id as usize) >= template_count {
                return Err(IrError::InvalidBytecode {
                    reason: "EmitOp branch template_id out of range",
                });
            }
            if !seg.t_offset.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "EmitOp segment t_offset is non-finite",
                });
            }
            write_f64(payload, seg.t_offset);
            payload.extend_from_slice(&seg.template_id.to_le_bytes());
        }
        write_u32(payload, branch.bursts.len())?;
        for burst in &branch.bursts {
            if (burst.child_op_index as usize) >= burst_op_count {
                return Err(IrError::InvalidBytecode {
                    reason: "EmitOp burst child_op_index out of range",
                });
            }
            if !burst.t_burst.is_finite() || !burst.local_pos.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "EmitOp burst timestamp or position is non-finite",
                });
            }
            write_f64(payload, burst.t_burst);
            write_vec3(payload, burst.local_pos);
            payload.extend_from_slice(&burst.child_op_index.to_le_bytes());
        }
    }
    Ok(())
}

fn decode_emit_op(
    cursor: &mut ByteCursor<'_>,
    template_count: usize,
    burst_op_count: usize,
) -> Result<EmitOp, IrError> {
    let pattern = decode_spawn_pattern(cursor)?;
    let count = cursor.read_u32()?;
    let wave_count = cursor.read_u32()?;
    let t_start = cursor.read_f64()?;
    let wave_dt = cursor.read_f64()?;
    let phase_step_deg = cursor.read_f64()?;
    let collision_group = cursor.read_u32()?;
    let collision_mask = cursor.read_u32()?;

    if count == 0 || wave_count == 0 {
        return Err(IrError::InvalidBytecode {
            reason: "decoded EmitOp count and wave_count must be >= 1",
        });
    }
    if !t_start.is_finite() || !wave_dt.is_finite() || !phase_step_deg.is_finite() {
        return Err(IrError::InvalidBytecode {
            reason: "decoded EmitOp timing or phase parameter is non-finite",
        });
    }

    let branch_count = cursor.read_u32()? as usize;
    if branch_count == 0 {
        return Err(IrError::InvalidBytecode {
            reason: "decoded EmitOp must contain at least one branch",
        });
    }
    let mut branches = Vec::with_capacity(branch_count);
    for _ in 0..branch_count {
        let seg_count = cursor.read_u32()? as usize;
        if seg_count == 0 {
            return Err(IrError::InvalidBytecode {
                reason: "decoded EmitBranch must contain at least one segment",
            });
        }
        let mut segments = Vec::with_capacity(seg_count);
        for _ in 0..seg_count {
            let t_offset = cursor.read_f64()?;
            let template_id = cursor.read_u32()?;
            if !t_offset.is_finite() || (template_id as usize) >= template_count {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded EmitBranch segment invalid",
                });
            }
            segments.push(BranchSegment {
                t_offset,
                template_id,
            });
        }
        let burst_count = cursor.read_u32()? as usize;
        let mut bursts = Vec::with_capacity(burst_count);
        for _ in 0..burst_count {
            let t_burst = cursor.read_f64()?;
            let local_pos = cursor.read_vec3()?;
            let child_op_index = cursor.read_u32()?;
            if !t_burst.is_finite()
                || !local_pos.is_finite()
                || (child_op_index as usize) >= burst_op_count
            {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded EmitBranch burst invalid",
                });
            }
            bursts.push(BurstTrigger {
                t_burst,
                local_pos,
                child_op_index,
            });
        }
        branches.push(EmitBranch { segments, bursts });
    }

    Ok(EmitOp {
        pattern,
        count,
        wave_count,
        t_start,
        wave_dt,
        phase_step_deg,
        collision_group,
        collision_mask,
        branches,
    })
}

fn encode_spawn_pattern(payload: &mut Vec<u8>, pattern: &SpawnPattern) -> Result<(), IrError> {
    match *pattern {
        SpawnPattern::Point {
            origin,
            yaw_deg,
            pitch_deg,
        } => {
            if !origin.is_finite() || !yaw_deg.is_finite() || !pitch_deg.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "Point SpawnPattern contains non-finite field",
                });
            }
            payload.push(0);
            write_vec3(payload, origin);
            write_f64(payload, yaw_deg);
            write_f64(payload, pitch_deg);
        }
        SpawnPattern::Ring {
            radius,
            phase_deg,
            tilt_deg,
        } => {
            if !radius.is_finite() || !phase_deg.is_finite() || !tilt_deg.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "Ring SpawnPattern contains non-finite field",
                });
            }
            payload.push(1);
            write_f64(payload, radius);
            write_f64(payload, phase_deg);
            write_f64(payload, tilt_deg);
        }
        SpawnPattern::Fan {
            spread_deg,
            radius,
            phase_deg,
            pitch_deg,
        } => {
            if !spread_deg.is_finite()
                || !radius.is_finite()
                || !phase_deg.is_finite()
                || !pitch_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "Fan SpawnPattern contains non-finite field",
                });
            }
            payload.push(2);
            write_f64(payload, spread_deg);
            write_f64(payload, radius);
            write_f64(payload, phase_deg);
            write_f64(payload, pitch_deg);
        }
        SpawnPattern::Sphere { radius, phase_deg } => {
            if !radius.is_finite() || !phase_deg.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "Sphere SpawnPattern contains non-finite field",
                });
            }
            payload.push(3);
            write_f64(payload, radius);
            write_f64(payload, phase_deg);
        }
        SpawnPattern::Spiral {
            turns,
            radius_start,
            radius_end,
            dt,
            phase_deg,
        } => {
            if !turns.is_finite()
                || !radius_start.is_finite()
                || !radius_end.is_finite()
                || !dt.is_finite()
                || !phase_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "Spiral SpawnPattern contains non-finite field",
                });
            }
            payload.push(4);
            write_f64(payload, turns);
            write_f64(payload, radius_start);
            write_f64(payload, radius_end);
            write_f64(payload, dt);
            write_f64(payload, phase_deg);
        }
        SpawnPattern::Line {
            start,
            end,
            yaw_deg,
            pitch_deg,
        } => {
            if !start.is_finite() || !end.is_finite() || !yaw_deg.is_finite() || !pitch_deg.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "Line SpawnPattern contains non-finite field",
                });
            }
            payload.push(5);
            write_vec3(payload, start);
            write_vec3(payload, end);
            write_f64(payload, yaw_deg);
            write_f64(payload, pitch_deg);
        }
        SpawnPattern::Polygon {
            sides,
            radius,
            inner_radius,
            phase_deg,
            tilt_deg,
        } => {
            if sides < 3
                || !radius.is_finite()
                || !inner_radius.is_finite()
                || !phase_deg.is_finite()
                || !tilt_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "Polygon SpawnPattern contains invalid field",
                });
            }
            payload.push(6);
            payload.extend_from_slice(&sides.to_le_bytes());
            write_f64(payload, radius);
            write_f64(payload, inner_radius);
            write_f64(payload, phase_deg);
            write_f64(payload, tilt_deg);
        }
        SpawnPattern::Helix {
            radius,
            height,
            turns,
            dt,
            phase_deg,
        } => {
            if !radius.is_finite()
                || !height.is_finite()
                || !turns.is_finite()
                || !dt.is_finite()
                || !phase_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "Helix SpawnPattern contains non-finite field",
                });
            }
            payload.push(7);
            write_f64(payload, radius);
            write_f64(payload, height);
            write_f64(payload, turns);
            write_f64(payload, dt);
            write_f64(payload, phase_deg);
        }
        SpawnPattern::Grid {
            cols,
            rows,
            spacing_x,
            spacing_y,
            yaw_deg,
            pitch_deg,
        } => {
            if cols == 0
                || rows == 0
                || !spacing_x.is_finite()
                || !spacing_y.is_finite()
                || !yaw_deg.is_finite()
                || !pitch_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "Grid SpawnPattern contains invalid field",
                });
            }
            payload.push(8);
            payload.extend_from_slice(&cols.to_le_bytes());
            payload.extend_from_slice(&rows.to_le_bytes());
            write_f64(payload, spacing_x);
            write_f64(payload, spacing_y);
            write_f64(payload, yaw_deg);
            write_f64(payload, pitch_deg);
        }
    }
    Ok(())
}

fn decode_spawn_pattern(cursor: &mut ByteCursor<'_>) -> Result<SpawnPattern, IrError> {
    match cursor.read_u8()? {
        0 => {
            let origin = cursor.read_vec3()?;
            let yaw_deg = cursor.read_f64()?;
            let pitch_deg = cursor.read_f64()?;
            if !origin.is_finite() || !yaw_deg.is_finite() || !pitch_deg.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Point SpawnPattern contains non-finite field",
                });
            }
            Ok(SpawnPattern::Point {
                origin,
                yaw_deg,
                pitch_deg,
            })
        }
        1 => {
            let radius = cursor.read_f64()?;
            let phase_deg = cursor.read_f64()?;
            let tilt_deg = cursor.read_f64()?;
            if !radius.is_finite() || !phase_deg.is_finite() || !tilt_deg.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Ring SpawnPattern contains non-finite field",
                });
            }
            Ok(SpawnPattern::Ring {
                radius,
                phase_deg,
                tilt_deg,
            })
        }
        2 => {
            let spread_deg = cursor.read_f64()?;
            let radius = cursor.read_f64()?;
            let phase_deg = cursor.read_f64()?;
            let pitch_deg = cursor.read_f64()?;
            if !spread_deg.is_finite()
                || !radius.is_finite()
                || !phase_deg.is_finite()
                || !pitch_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Fan SpawnPattern contains non-finite field",
                });
            }
            Ok(SpawnPattern::Fan {
                spread_deg,
                radius,
                phase_deg,
                pitch_deg,
            })
        }
        3 => {
            let radius = cursor.read_f64()?;
            let phase_deg = cursor.read_f64()?;
            if !radius.is_finite() || !phase_deg.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Sphere SpawnPattern contains non-finite field",
                });
            }
            Ok(SpawnPattern::Sphere { radius, phase_deg })
        }
        4 => {
            let turns = cursor.read_f64()?;
            let radius_start = cursor.read_f64()?;
            let radius_end = cursor.read_f64()?;
            let dt = cursor.read_f64()?;
            let phase_deg = cursor.read_f64()?;
            if !turns.is_finite()
                || !radius_start.is_finite()
                || !radius_end.is_finite()
                || !dt.is_finite()
                || !phase_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Spiral SpawnPattern contains non-finite field",
                });
            }
            Ok(SpawnPattern::Spiral {
                turns,
                radius_start,
                radius_end,
                dt,
                phase_deg,
            })
        }
        5 => {
            let start = cursor.read_vec3()?;
            let end = cursor.read_vec3()?;
            let yaw_deg = cursor.read_f64()?;
            let pitch_deg = cursor.read_f64()?;
            if !start.is_finite() || !end.is_finite() || !yaw_deg.is_finite() || !pitch_deg.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Line SpawnPattern contains non-finite field",
                });
            }
            Ok(SpawnPattern::Line {
                start,
                end,
                yaw_deg,
                pitch_deg,
            })
        }
        6 => {
            let sides = cursor.read_u32()?;
            let radius = cursor.read_f64()?;
            let inner_radius = cursor.read_f64()?;
            let phase_deg = cursor.read_f64()?;
            let tilt_deg = cursor.read_f64()?;
            if sides < 3
                || !radius.is_finite()
                || !inner_radius.is_finite()
                || !phase_deg.is_finite()
                || !tilt_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Polygon SpawnPattern contains invalid field",
                });
            }
            Ok(SpawnPattern::Polygon {
                sides,
                radius,
                inner_radius,
                phase_deg,
                tilt_deg,
            })
        }
        7 => {
            let radius = cursor.read_f64()?;
            let height = cursor.read_f64()?;
            let turns = cursor.read_f64()?;
            let dt = cursor.read_f64()?;
            let phase_deg = cursor.read_f64()?;
            if !radius.is_finite()
                || !height.is_finite()
                || !turns.is_finite()
                || !dt.is_finite()
                || !phase_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Helix SpawnPattern contains non-finite field",
                });
            }
            Ok(SpawnPattern::Helix {
                radius,
                height,
                turns,
                dt,
                phase_deg,
            })
        }
        8 => {
            let cols = cursor.read_u32()?;
            let rows = cursor.read_u32()?;
            let spacing_x = cursor.read_f64()?;
            let spacing_y = cursor.read_f64()?;
            let yaw_deg = cursor.read_f64()?;
            let pitch_deg = cursor.read_f64()?;
            if cols == 0
                || rows == 0
                || !spacing_x.is_finite()
                || !spacing_y.is_finite()
                || !yaw_deg.is_finite()
                || !pitch_deg.is_finite()
            {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded Grid SpawnPattern contains invalid field",
                });
            }
            Ok(SpawnPattern::Grid {
                cols,
                rows,
                spacing_x,
                spacing_y,
                yaw_deg,
                pitch_deg,
            })
        }
        _ => Err(IrError::InvalidBytecode {
            reason: "unknown SpawnPattern tag",
        }),
    }
}
