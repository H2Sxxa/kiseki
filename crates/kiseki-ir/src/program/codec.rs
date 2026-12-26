//! Top-level `.kir` program framing, section encoding, and atomic decoding.

use crate::bytecode::{KIR_MAGIC, validate_magic};
use crate::error::IrError;
use crate::program::codec_emit::{decode_emit_ops_section, encode_emit_ops_section};
use crate::program::codec_primitives::{
    ByteCursor, decode_sdf_node, decode_trajectory, encode_sdf_node, encode_trajectory, write_f32,
    write_f64, write_string, write_u32, write_vec3,
};
use crate::program::codec_triggers::{
    decode_color_cycle, decode_manifest, decode_trigger_rule, encode_color_cycle, encode_manifest,
    encode_trigger_rule,
};
use crate::program::{
    AttachMode, BindingManifest, ColorCycle, CurveTemplate, EmitOp, HitPolicy, KIR_HEADER_BYTES,
    KirProgram, LifecycleEnvelope, PoseMode, SpawnInstance, TriggerRule,
};
use crate::version::{ProgramHeader, SchemaVersion};

const TRAILER_TAG_SPAWN_ORIGIN_TIMES: u8 = 1;
const TRAILER_TAG_TEMPLATE_ASSET_SYMBOLS: u8 = 2;
const TRAILER_TAG_TEMPLATE_ATTACH: u8 = 3;
const TRAILER_TAG_TEMPLATE_TRIGGERS: u8 = 4;
const TRAILER_TAG_TEMPLATE_COLOR_CYCLES: u8 = 5;
const TRAILER_TAG_SPAWN_PITCHES: u8 = 6;
const TRAILER_TAG_EMIT_OPS: u8 = 7;
const TRAILER_TAG_TEMPLATE_ENVELOPES: u8 = 8;
const TRAILER_TAG_TEMPLATE_HIT_POLICY: u8 = 9;
const TRAILER_TAG_POSE_MODE: u8 = 10;
const TRAILER_TAG_TEMPLATE_SHOT_NAMES: u8 = 11;

impl KirProgram {
    /// Encodes this program into deterministic little-endian `.kir` binary bytes.
    pub fn encode(&self) -> Result<Vec<u8>, IrError> {
        // Reserve header + estimated payload size up front to avoid reallocations and double-copy.
        let est_payload = self.templates.len() * 96
            + self.spawns.len() * 52
            + (self.emit_ops.len() + self.burst_ops.len()) * 96
            + 64;
        let mut out = Vec::with_capacity(KIR_HEADER_BYTES + est_payload);
        out.extend_from_slice(&KIR_MAGIC);
        out.extend_from_slice(&self.schema.major.to_le_bytes());
        out.extend_from_slice(&self.schema.minor.to_le_bytes());
        out.extend_from_slice(&self.schema.patch.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());

        encode_templates(&mut out, &self.templates)?;
        encode_spawns(&mut out, &self.spawns, self.templates.len())?;
        encode_manifest(&mut out, &self.manifest)?;
        encode_origin_trailer(&mut out, &self.spawns)?;
        encode_asset_trailer(&mut out, &self.templates)?;
        encode_attach_trailer(&mut out, &self.templates)?;
        encode_trigger_trailer(&mut out, &self.templates)?;
        encode_cycle_trailer(&mut out, &self.templates)?;
        encode_pitch_trailer(&mut out, &self.spawns)?;
        encode_emit_ops_trailer(&mut out, &self.emit_ops, &self.burst_ops, self.templates.len())?;
        encode_envelope_trailer(&mut out, &self.templates)?;
        encode_hit_policy_trailer(&mut out, &self.templates)?;
        if self.pose != PoseMode::Look {
            out.push(TRAILER_TAG_POSE_MODE);
            out.push(self.pose as u8);
        }
        encode_shot_name_trailer(&mut out, &self.templates)?;

        let payload_len =
            u32::try_from(out.len() - KIR_HEADER_BYTES).map_err(|_| IrError::InvalidBytecode {
                reason: "encoded .kir payload exceeds u32::MAX bytes",
            })?;
        out[10..14].copy_from_slice(&payload_len.to_le_bytes());
        Ok(out)
    }

    /// Parses and validates only the fixed `.kir` header and payload length framing.
    pub fn decode_header(bytes: &[u8]) -> Result<ProgramHeader, IrError> {
        if bytes.len() < KIR_HEADER_BYTES {
            return Err(IrError::InvalidBytecode {
                reason: "input shorter than 14-byte .kir header",
            });
        }
        let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
        validate_magic(magic)?;

        let major = u16::from_le_bytes([bytes[4], bytes[5]]);
        let minor = u16::from_le_bytes([bytes[6], bytes[7]]);
        let patch = u16::from_le_bytes([bytes[8], bytes[9]]);
        let bytecode_len = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]);

        let expected_total = KIR_HEADER_BYTES
            .checked_add(bytecode_len as usize)
            .ok_or(IrError::InvalidBytecode {
                reason: "bytecode_len overflow",
            })?;
        if bytes.len() != expected_total {
            return Err(IrError::InvalidBytecode {
                reason: "input byte length does not match header bytecode_len",
            });
        }

        Ok(ProgramHeader::new(
            SchemaVersion::new(major, minor, patch),
            bytecode_len,
        ))
    }

    /// Atomically validates header schema compatibility and decodes a `.kir` binary payload.
    ///
    /// Incompatible major schema versions are rejected before reading any payload bytes.
    pub fn decode(bytes: &[u8], supported: SchemaVersion) -> Result<Self, IrError> {
        let header = Self::decode_header(bytes)?;
        header.validate_against(supported)?;

        let mut cursor = ByteCursor::new(&bytes[KIR_HEADER_BYTES..]);
        let mut templates = decode_templates(&mut cursor)?;
        let mut spawns = decode_spawns(&mut cursor, templates.len())?;

        // Backward-compatible with v0.1.0 payloads that omit the manifest trailer.
        let manifest = if cursor.remaining() == 0 {
            BindingManifest::default()
        } else {
            decode_manifest(&mut cursor)?
        };

        let mut emit_ops = Vec::new();
        let mut burst_ops = Vec::new();
        let mut pose = PoseMode::Look;
        decode_trailers(
            &mut cursor,
            &mut templates,
            &mut spawns,
            &mut emit_ops,
            &mut burst_ops,
            &mut pose,
        )?;

        if cursor.remaining() != 0 {
            return Err(IrError::InvalidBytecode {
                reason: "unexpected trailing bytes in .kir payload",
            });
        }

        let program = Self {
            schema: header.schema,
            templates,
            spawns,
            emit_ops,
            burst_ops,
            manifest,
            pose,
        };
        // Validate expanded instance count does not overflow on untrusted bytecode.
        let _ = program.total_instance_count()?;
        Ok(program)
    }
}

fn encode_templates(payload: &mut Vec<u8>, templates: &[CurveTemplate]) -> Result<(), IrError> {
    write_u32(payload, templates.len())?;
    for tpl in templates {
        encode_trajectory(payload, &tpl.trajectory);
        encode_sdf_node(payload, tpl.sdf.node());
        write_f64(payload, tpl.bounding_radius);
        write_f64(payload, tpl.lifetime);
        for c in tpl.color_rgba {
            write_f32(payload, c);
        }
        write_f32(payload, tpl.emissive);
        payload.extend_from_slice(&tpl.atlas_id.to_le_bytes());
    }
    Ok(())
}

fn encode_spawns(
    payload: &mut Vec<u8>,
    spawns: &[SpawnInstance],
    template_count: usize,
) -> Result<(), IrError> {
    write_u32(payload, spawns.len())?;
    for spawn in spawns {
        if (spawn.template_id as usize) >= template_count {
            return Err(IrError::InvalidBytecode {
                reason: "spawn template_id out of range",
            });
        }
        payload.extend_from_slice(&spawn.template_id.to_le_bytes());
        write_f64(payload, spawn.t_birth);
        write_vec3(payload, spawn.position_offset);
        write_f64(payload, spawn.yaw_rad);
        payload.extend_from_slice(&spawn.collision_group.to_le_bytes());
        payload.extend_from_slice(&spawn.collision_mask.to_le_bytes());
    }
    Ok(())
}

fn encode_origin_trailer(payload: &mut Vec<u8>, spawns: &[SpawnInstance]) -> Result<(), IrError> {
    let overrides: Vec<(u32, f64)> = spawns
        .iter()
        .enumerate()
        .filter_map(|(idx, s)| s.t_origin.map(|t| (idx as u32, t)))
        .collect();
    if overrides.is_empty() {
        return Ok(());
    }
    payload.push(TRAILER_TAG_SPAWN_ORIGIN_TIMES);
    write_u32(payload, overrides.len())?;
    for (idx, t_origin) in overrides {
        if !t_origin.is_finite() {
            return Err(IrError::InvalidBytecode {
                reason: "spawn t_origin is non-finite",
            });
        }
        payload.extend_from_slice(&idx.to_le_bytes());
        write_f64(payload, t_origin);
    }
    Ok(())
}

fn encode_asset_trailer(
    payload: &mut Vec<u8>,
    templates: &[CurveTemplate],
) -> Result<(), IrError> {
    let overrides: Vec<(u32, &str)> = templates
        .iter()
        .enumerate()
        .filter_map(|(idx, tpl)| tpl.asset_symbol.as_deref().map(|s| (idx as u32, s)))
        .collect();
    if overrides.is_empty() {
        return Ok(());
    }
    payload.push(TRAILER_TAG_TEMPLATE_ASSET_SYMBOLS);
    write_u32(payload, overrides.len())?;
    for (idx, symbol) in overrides {
        payload.extend_from_slice(&idx.to_le_bytes());
        write_string(payload, symbol)?;
    }
    Ok(())
}

fn encode_attach_trailer(
    payload: &mut Vec<u8>,
    templates: &[CurveTemplate],
) -> Result<(), IrError> {
    let overrides: Vec<(u32, AttachMode, Option<&str>)> = templates
        .iter()
        .enumerate()
        .filter(|(_, tpl)| tpl.attach_mode != AttachMode::Default || tpl.anchor_symbol.is_some())
        .map(|(idx, tpl)| (idx as u32, tpl.attach_mode, tpl.anchor_symbol.as_deref()))
        .collect();
    if overrides.is_empty() {
        return Ok(());
    }
    payload.push(TRAILER_TAG_TEMPLATE_ATTACH);
    write_u32(payload, overrides.len())?;
    for (idx, mode, symbol) in overrides {
        payload.extend_from_slice(&idx.to_le_bytes());
        payload.push(mode as u8);
        match symbol {
            Some(sym) => {
                payload.push(1);
                write_string(payload, sym)?;
            }
            None => payload.push(0),
        }
    }
    Ok(())
}

fn encode_trigger_trailer(
    payload: &mut Vec<u8>,
    templates: &[CurveTemplate],
) -> Result<(), IrError> {
    let overrides: Vec<(u32, &[TriggerRule])> = templates
        .iter()
        .enumerate()
        .filter(|(_, tpl)| !tpl.triggers.is_empty())
        .map(|(idx, tpl)| (idx as u32, tpl.triggers.as_slice()))
        .collect();
    if overrides.is_empty() {
        return Ok(());
    }
    payload.push(TRAILER_TAG_TEMPLATE_TRIGGERS);
    write_u32(payload, overrides.len())?;
    for (idx, rules) in overrides {
        payload.extend_from_slice(&idx.to_le_bytes());
        write_u32(payload, rules.len())?;
        for rule in rules {
            encode_trigger_rule(payload, rule)?;
        }
    }
    Ok(())
}

fn encode_cycle_trailer(
    payload: &mut Vec<u8>,
    templates: &[CurveTemplate],
) -> Result<(), IrError> {
    let overrides: Vec<(u32, ColorCycle)> = templates
        .iter()
        .enumerate()
        .filter_map(|(idx, tpl)| tpl.color_cycle.map(|c| (idx as u32, c)))
        .collect();
    if overrides.is_empty() {
        return Ok(());
    }
    payload.push(TRAILER_TAG_TEMPLATE_COLOR_CYCLES);
    write_u32(payload, overrides.len())?;
    for (idx, cycle) in overrides {
        payload.extend_from_slice(&idx.to_le_bytes());
        encode_color_cycle(payload, &cycle)?;
    }
    Ok(())
}

fn encode_envelope_trailer(
    payload: &mut Vec<u8>,
    templates: &[CurveTemplate],
) -> Result<(), IrError> {
    let overrides: Vec<(u32, LifecycleEnvelope)> = templates
        .iter()
        .enumerate()
        .filter_map(|(idx, tpl)| tpl.envelope.filter(|e| !e.is_none()).map(|e| (idx as u32, e)))
        .collect();
    if overrides.is_empty() {
        return Ok(());
    }
    payload.push(TRAILER_TAG_TEMPLATE_ENVELOPES);
    write_u32(payload, overrides.len())?;
    for (idx, env) in overrides {
        if !env.telegraph.is_finite()
            || !env.expand.is_finite()
            || !env.collapse.is_finite()
            || env.telegraph < 0.0
            || env.expand < 0.0
            || env.collapse < 0.0
        {
            return Err(IrError::InvalidBytecode {
                reason: "template lifecycle envelope contains negative or non-finite duration",
            });
        }
        payload.extend_from_slice(&idx.to_le_bytes());
        write_f32(payload, env.telegraph);
        write_f32(payload, env.expand);
        write_f32(payload, env.collapse);
    }
    Ok(())
}

fn encode_hit_policy_trailer(
    payload: &mut Vec<u8>,
    templates: &[CurveTemplate],
) -> Result<(), IrError> {
    let overrides: Vec<(u32, HitPolicy)> = templates
        .iter()
        .enumerate()
        .filter(|(_, tpl)| tpl.hit_policy != HitPolicy::Despawn)
        .map(|(idx, tpl)| (idx as u32, tpl.hit_policy))
        .collect();
    if overrides.is_empty() {
        return Ok(());
    }
    payload.push(TRAILER_TAG_TEMPLATE_HIT_POLICY);
    write_u32(payload, overrides.len())?;
    for (idx, policy) in overrides {
        payload.extend_from_slice(&idx.to_le_bytes());
        payload.push(policy as u8);
    }
    Ok(())
}

fn encode_shot_name_trailer(
    payload: &mut Vec<u8>,
    templates: &[CurveTemplate],
) -> Result<(), IrError> {
    let overrides: Vec<(u32, &str)> = templates
        .iter()
        .enumerate()
        .filter_map(|(idx, tpl)| tpl.shot_name.as_deref().map(|s| (idx as u32, s)))
        .collect();
    if overrides.is_empty() {
        return Ok(());
    }
    payload.push(TRAILER_TAG_TEMPLATE_SHOT_NAMES);
    write_u32(payload, overrides.len())?;
    for (idx, name) in overrides {
        payload.extend_from_slice(&idx.to_le_bytes());
        write_string(payload, name)?;
    }
    Ok(())
}

fn encode_pitch_trailer(payload: &mut Vec<u8>, spawns: &[SpawnInstance]) -> Result<(), IrError> {
    let count = spawns.iter().filter(|s| s.pitch_rad != 0.0).count();
    if count == 0 {
        return Ok(());
    }
    payload.push(TRAILER_TAG_SPAWN_PITCHES);
    write_u32(payload, count)?;
    for (idx, spawn) in spawns.iter().enumerate() {
        if spawn.pitch_rad != 0.0 {
            if !spawn.pitch_rad.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "spawn pitch_rad is non-finite",
                });
            }
            payload.extend_from_slice(&(idx as u32).to_le_bytes());
            write_f64(payload, spawn.pitch_rad);
        }
    }
    Ok(())
}

fn encode_emit_ops_trailer(
    payload: &mut Vec<u8>,
    emit_ops: &[EmitOp],
    burst_ops: &[EmitOp],
    template_count: usize,
) -> Result<(), IrError> {
    if emit_ops.is_empty() && burst_ops.is_empty() {
        return Ok(());
    }
    payload.push(TRAILER_TAG_EMIT_OPS);
    encode_emit_ops_section(payload, emit_ops, burst_ops, template_count)
}

fn decode_templates(cursor: &mut ByteCursor<'_>) -> Result<Vec<CurveTemplate>, IrError> {
    let count = cursor.read_u32()? as usize;
    let mut templates = Vec::with_capacity(count);
    for _ in 0..count {
        let trajectory = decode_trajectory(cursor)?;
        let sdf = decode_sdf_node(cursor)?.validate()?;
        let bounding_radius = cursor.read_f64()?;
        if !bounding_radius.is_finite() || bounding_radius < 0.0 {
            return Err(IrError::InvalidGeometry {
                primitive: "CurveTemplate",
                reason: "bounding_radius must be finite and >= 0",
            });
        }
        let lifetime = cursor.read_f64()?;
        if lifetime.is_nan() || lifetime < 0.0 {
            return Err(IrError::InvalidBytecode {
                reason: "template lifetime must be non-NaN and >= 0",
            });
        }
        let color_rgba = [
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
        ];
        let emissive = cursor.read_f32()?;
        let atlas_id = cursor.read_u32()?;
        templates.push(CurveTemplate {
            trajectory,
            sdf,
            bounding_radius,
            lifetime,
            color_rgba,
            emissive,
            atlas_id,
            asset_symbol: None,
            attach_mode: AttachMode::Default,
            anchor_symbol: None,
            triggers: Vec::new(),
            color_cycle: None,
            envelope: None,
            hit_policy: HitPolicy::Despawn,
            shot_name: None,
        });
    }
    Ok(templates)
}

fn decode_spawns(
    cursor: &mut ByteCursor<'_>,
    template_count: usize,
) -> Result<Vec<SpawnInstance>, IrError> {
    let count = cursor.read_u32()? as usize;
    let mut spawns = Vec::with_capacity(count);
    for _ in 0..count {
        let template_id = cursor.read_u32()?;
        if (template_id as usize) >= template_count {
            return Err(IrError::InvalidBytecode {
                reason: "decoded spawn template_id out of range",
            });
        }
        let t_birth = cursor.read_f64()?;
        let position_offset = cursor.read_vec3()?;
        let yaw_rad = cursor.read_f64()?;
        if !t_birth.is_finite() || !position_offset.is_finite() || !yaw_rad.is_finite() {
            return Err(IrError::InvalidBytecode {
                reason: "spawn transform or birth time is non-finite",
            });
        }
        let collision_group = cursor.read_u32()?;
        let collision_mask = cursor.read_u32()?;
        spawns.push(SpawnInstance {
            template_id,
            t_birth,
            t_origin: None,
            position_offset,
            yaw_rad,
            pitch_rad: 0.0,
            collision_group,
            collision_mask,
        });
    }
    Ok(spawns)
}

fn decode_trailers(
    cursor: &mut ByteCursor<'_>,
    templates: &mut [CurveTemplate],
    spawns: &mut [SpawnInstance],
    emit_ops: &mut Vec<EmitOp>,
    burst_ops: &mut Vec<EmitOp>,
    pose: &mut PoseMode,
) -> Result<(), IrError> {
    let mut seen = [false; 12];
    while cursor.remaining() > 0 {
        let tag = cursor.read_u8()?;
        let slot = usize::from(tag);
        if slot == 0 || slot >= seen.len() {
            return Err(IrError::InvalidBytecode {
                reason: "unknown .kir trailer tag",
            });
        }
        if seen[slot] {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate .kir trailer block",
            });
        }
        seen[slot] = true;
        match tag {
            TRAILER_TAG_SPAWN_ORIGIN_TIMES => decode_origin_trailer(cursor, spawns)?,
            TRAILER_TAG_TEMPLATE_ASSET_SYMBOLS => decode_asset_trailer(cursor, templates)?,
            TRAILER_TAG_TEMPLATE_ATTACH => decode_attach_trailer(cursor, templates)?,
            TRAILER_TAG_TEMPLATE_TRIGGERS => decode_trigger_trailer(cursor, templates)?,
            TRAILER_TAG_TEMPLATE_COLOR_CYCLES => decode_cycle_trailer(cursor, templates)?,
            TRAILER_TAG_SPAWN_PITCHES => decode_pitch_trailer(cursor, spawns)?,
            TRAILER_TAG_EMIT_OPS => {
                let (roots, bursts) = decode_emit_ops_section(cursor, templates.len())?;
                *emit_ops = roots;
                *burst_ops = bursts;
            }
            TRAILER_TAG_TEMPLATE_ENVELOPES => decode_envelope_trailer(cursor, templates)?,
            TRAILER_TAG_TEMPLATE_HIT_POLICY => decode_hit_policy_trailer(cursor, templates)?,
            TRAILER_TAG_POSE_MODE => *pose = PoseMode::from_tag(cursor.read_u8()?)?,
            TRAILER_TAG_TEMPLATE_SHOT_NAMES => decode_shot_name_trailer(cursor, templates)?,
            _ => unreachable!(),
        }
    }
    Ok(())
}

fn decode_origin_trailer(
    cursor: &mut ByteCursor<'_>,
    spawns: &mut [SpawnInstance],
) -> Result<(), IrError> {
    let count = cursor.read_u32()? as usize;
    if count > spawns.len() {
        return Err(IrError::InvalidBytecode {
            reason: "origin timestamp override count exceeds spawn count",
        });
    }
    for _ in 0..count {
        let idx = cursor.read_u32()? as usize;
        let t_origin = cursor.read_f64()?;
        let spawn = spawns.get_mut(idx).ok_or(IrError::InvalidBytecode {
            reason: "decoded origin timestamp override index out of range",
        })?;
        if !t_origin.is_finite() {
            return Err(IrError::InvalidBytecode {
                reason: "decoded spawn t_origin is non-finite",
            });
        }
        if spawn.t_origin.is_some() {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate origin timestamp override for spawn",
            });
        }
        spawn.t_origin = Some(t_origin);
    }
    Ok(())
}

fn decode_asset_trailer(
    cursor: &mut ByteCursor<'_>,
    templates: &mut [CurveTemplate],
) -> Result<(), IrError> {
    let count = cursor.read_u32()? as usize;
    if count > templates.len() {
        return Err(IrError::InvalidBytecode {
            reason: "template asset symbol count exceeds template count",
        });
    }
    for _ in 0..count {
        let idx = cursor.read_u32()? as usize;
        let symbol = cursor.read_string()?;
        let tpl = templates.get_mut(idx).ok_or(IrError::InvalidBytecode {
            reason: "decoded template asset symbol index out of range",
        })?;
        if tpl.asset_symbol.is_some() {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate template asset symbol override",
            });
        }
        tpl.asset_symbol = Some(symbol);
    }
    Ok(())
}

fn decode_attach_trailer(
    cursor: &mut ByteCursor<'_>,
    templates: &mut [CurveTemplate],
) -> Result<(), IrError> {
    let count = cursor.read_u32()? as usize;
    if count > templates.len() {
        return Err(IrError::InvalidBytecode {
            reason: "template attach override count exceeds template count",
        });
    }
    for _ in 0..count {
        let idx = cursor.read_u32()? as usize;
        let mode = AttachMode::from_tag(cursor.read_u8()?)?;
        let symbol = match cursor.read_u8()? {
            0 => None,
            1 => Some(cursor.read_string()?),
            _ => {
                return Err(IrError::InvalidBytecode {
                    reason: "invalid template anchor symbol presence flag",
                });
            }
        };
        let tpl = templates.get_mut(idx).ok_or(IrError::InvalidBytecode {
            reason: "decoded template attach index out of range",
        })?;
        if tpl.attach_mode != AttachMode::Default || tpl.anchor_symbol.is_some() {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate template attach override",
            });
        }
        tpl.attach_mode = mode;
        tpl.anchor_symbol = symbol;
    }
    Ok(())
}

fn decode_trigger_trailer(
    cursor: &mut ByteCursor<'_>,
    templates: &mut [CurveTemplate],
) -> Result<(), IrError> {
    let count = cursor.read_u32()? as usize;
    if count > templates.len() {
        return Err(IrError::InvalidBytecode {
            reason: "template trigger override count exceeds template count",
        });
    }
    for _ in 0..count {
        let idx = cursor.read_u32()? as usize;
        let tpl = templates.get_mut(idx).ok_or(IrError::InvalidBytecode {
            reason: "decoded template trigger index out of range",
        })?;
        if !tpl.triggers.is_empty() {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate template trigger override",
            });
        }
        let rule_count = cursor.read_u32()? as usize;
        let mut rules = Vec::with_capacity(rule_count);
        for _ in 0..rule_count {
            rules.push(decode_trigger_rule(cursor)?);
        }
        tpl.triggers = rules;
    }
    Ok(())
}

fn decode_cycle_trailer(
    cursor: &mut ByteCursor<'_>,
    templates: &mut [CurveTemplate],
) -> Result<(), IrError> {
    let count = cursor.read_u32()? as usize;
    if count > templates.len() {
        return Err(IrError::InvalidBytecode {
            reason: "template color cycle count exceeds template count",
        });
    }
    for _ in 0..count {
        let idx = cursor.read_u32()? as usize;
        let cycle = decode_color_cycle(cursor)?;
        let tpl = templates.get_mut(idx).ok_or(IrError::InvalidBytecode {
            reason: "decoded template color cycle index out of range",
        })?;
        if tpl.color_cycle.is_some() {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate template color cycle override",
            });
        }
        tpl.color_cycle = Some(cycle);
    }
    Ok(())
}

fn decode_envelope_trailer(
    cursor: &mut ByteCursor<'_>,
    templates: &mut [CurveTemplate],
) -> Result<(), IrError> {
    let count = cursor.read_u32()? as usize;
    if count > templates.len() {
        return Err(IrError::InvalidBytecode {
            reason: "template envelope count exceeds template count",
        });
    }
    for _ in 0..count {
        let idx = cursor.read_u32()? as usize;
        let telegraph = cursor.read_f32()?;
        let expand = cursor.read_f32()?;
        let collapse = cursor.read_f32()?;
        if !telegraph.is_finite()
            || !expand.is_finite()
            || !collapse.is_finite()
            || telegraph < 0.0
            || expand < 0.0
            || collapse < 0.0
        {
            return Err(IrError::InvalidBytecode {
                reason: "decoded template lifecycle envelope has invalid duration",
            });
        }
        let tpl = templates.get_mut(idx).ok_or(IrError::InvalidBytecode {
            reason: "decoded template envelope index out of range",
        })?;
        if tpl.envelope.is_some() {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate template lifecycle envelope override",
            });
        }
        tpl.envelope = Some(LifecycleEnvelope {
            telegraph,
            expand,
            collapse,
        });
    }
    Ok(())
}

fn decode_hit_policy_trailer(
    cursor: &mut ByteCursor<'_>,
    templates: &mut [CurveTemplate],
) -> Result<(), IrError> {
    let count = cursor.read_u32()? as usize;
    if count > templates.len() {
        return Err(IrError::InvalidBytecode {
            reason: "template hit_policy override count exceeds template count",
        });
    }
    for _ in 0..count {
        let idx = cursor.read_u32()? as usize;
        let policy = HitPolicy::from_tag(cursor.read_u8()?)?;
        let tpl = templates.get_mut(idx).ok_or(IrError::InvalidBytecode {
            reason: "decoded template hit_policy index out of range",
        })?;
        if tpl.hit_policy != HitPolicy::Despawn {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate template hit_policy override",
            });
        }
        tpl.hit_policy = policy;
    }
    Ok(())
}

fn decode_shot_name_trailer(
    cursor: &mut ByteCursor<'_>,
    templates: &mut [CurveTemplate],
) -> Result<(), IrError> {
    let count = cursor.read_u32()? as usize;
    if count > templates.len() {
        return Err(IrError::InvalidBytecode {
            reason: "template shot_name count exceeds template count",
        });
    }
    for _ in 0..count {
        let idx = cursor.read_u32()? as usize;
        let name = cursor.read_string()?;
        let tpl = templates.get_mut(idx).ok_or(IrError::InvalidBytecode {
            reason: "decoded template shot_name index out of range",
        })?;
        if tpl.shot_name.is_some() {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate template shot_name override",
            });
        }
        tpl.shot_name = Some(name);
    }
    Ok(())
}

fn decode_pitch_trailer(
    cursor: &mut ByteCursor<'_>,
    spawns: &mut [SpawnInstance],
) -> Result<(), IrError> {
    let count = cursor.read_u32()? as usize;
    if count > spawns.len() {
        return Err(IrError::InvalidBytecode {
            reason: "spawn pitch override count exceeds spawn count",
        });
    }
    for _ in 0..count {
        let idx = cursor.read_u32()? as usize;
        let pitch_rad = cursor.read_f64()?;
        let spawn = spawns.get_mut(idx).ok_or(IrError::InvalidBytecode {
            reason: "decoded spawn pitch override index out of range",
        })?;
        if !pitch_rad.is_finite() {
            return Err(IrError::InvalidBytecode {
                reason: "decoded spawn pitch_rad is non-finite",
            });
        }
        if spawn.pitch_rad != 0.0 {
            return Err(IrError::InvalidBytecode {
                reason: "duplicate pitch override for spawn",
            });
        }
        spawn.pitch_rad = pitch_rad;
    }
    Ok(())
}
