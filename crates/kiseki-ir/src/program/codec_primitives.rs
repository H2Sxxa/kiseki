//! Low-level binary cursor and trajectory/SDF primitive codecs for `.kir`.

use crate::error::IrError;
use crate::math::Vec3;
use crate::sdf::{LipschitzBound, SdfNode, SdfPrimitive};
use crate::trajectory::TrajectoryPrimitive;

pub(crate) fn write_u32(out: &mut Vec<u8>, value: usize) -> Result<(), IrError> {
    let raw = u32::try_from(value).map_err(|_| IrError::InvalidBytecode {
        reason: "collection count exceeds u32::MAX",
    })?;
    out.extend_from_slice(&raw.to_le_bytes());
    Ok(())
}

pub(crate) fn write_f64(out: &mut Vec<u8>, value: f64) {
    out.extend_from_slice(&value.to_bits().to_le_bytes());
}

pub(crate) fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_bits().to_le_bytes());
}

pub(crate) fn write_vec3(out: &mut Vec<u8>, v: Vec3) {
    write_f64(out, v.x);
    write_f64(out, v.y);
    write_f64(out, v.z);
}

pub(crate) fn write_string(out: &mut Vec<u8>, value: &str) -> Result<(), IrError> {
    write_u32(out, value.len())?;
    out.extend_from_slice(value.as_bytes());
    Ok(())
}

pub(crate) struct ByteCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteCursor<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub(crate) fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub(crate) fn read_bytes<const N: usize>(&mut self) -> Result<[u8; N], IrError> {
        let end = self.pos.checked_add(N).ok_or(IrError::InvalidBytecode {
            reason: "cursor overflow",
        })?;
        if end > self.data.len() {
            return Err(IrError::InvalidBytecode {
                reason: "unexpected end of .kir payload",
            });
        }
        let mut buf = [0u8; N];
        buf.copy_from_slice(&self.data[self.pos..end]);
        self.pos = end;
        Ok(buf)
    }

    pub(crate) fn read_u8(&mut self) -> Result<u8, IrError> {
        Ok(self.read_bytes::<1>()?[0])
    }

    pub(crate) fn read_u32(&mut self) -> Result<u32, IrError> {
        Ok(u32::from_le_bytes(self.read_bytes::<4>()?))
    }

    pub(crate) fn read_f32(&mut self) -> Result<f32, IrError> {
        Ok(f32::from_bits(u32::from_le_bytes(self.read_bytes::<4>()?)))
    }

    pub(crate) fn read_f64(&mut self) -> Result<f64, IrError> {
        Ok(f64::from_bits(u64::from_le_bytes(self.read_bytes::<8>()?)))
    }

    pub(crate) fn read_vec3(&mut self) -> Result<Vec3, IrError> {
        Ok(Vec3::new(
            self.read_f64()?,
            self.read_f64()?,
            self.read_f64()?,
        ))
    }

    pub(crate) fn read_string(&mut self) -> Result<String, IrError> {
        let len = self.read_u32()? as usize;
        let end = self.pos.checked_add(len).ok_or(IrError::InvalidBytecode {
            reason: "string length overflow",
        })?;
        if end > self.data.len() {
            return Err(IrError::InvalidBytecode {
                reason: "unexpected end of .kir payload while reading string",
            });
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        let s = core::str::from_utf8(slice).map_err(|_| IrError::InvalidBytecode {
            reason: "invalid UTF-8 string in .kir manifest",
        })?;
        Ok(s.to_string())
    }
}

pub(crate) fn encode_trajectory(out: &mut Vec<u8>, traj: &TrajectoryPrimitive) {
    match *traj {
        TrajectoryPrimitive::Static { origin } => {
            out.push(0);
            write_vec3(out, origin);
        }
        TrajectoryPrimitive::Linear { origin, velocity } => {
            out.push(1);
            write_vec3(out, origin);
            write_vec3(out, velocity);
        }
        TrajectoryPrimitive::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => {
            out.push(2);
            write_vec3(out, origin);
            write_vec3(out, velocity);
            write_vec3(out, acceleration);
        }
        TrajectoryPrimitive::CircularArc {
            center,
            radius,
            initial_angle,
            angular_velocity,
            axial_velocity,
        } => {
            out.push(3);
            write_vec3(out, center);
            write_f64(out, radius);
            write_f64(out, initial_angle);
            write_f64(out, angular_velocity);
            write_f64(out, axial_velocity);
        }
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => {
            out.push(4);
            write_vec3(out, p0);
            write_vec3(out, v0);
            write_vec3(out, p1);
            write_vec3(out, v1);
            write_f64(out, duration);
        }
    }
}

pub(crate) fn decode_trajectory(cursor: &mut ByteCursor<'_>) -> Result<TrajectoryPrimitive, IrError> {
    match cursor.read_u8()? {
        0 => TrajectoryPrimitive::static_at(cursor.read_vec3()?),
        1 => TrajectoryPrimitive::linear(cursor.read_vec3()?, cursor.read_vec3()?),
        2 => TrajectoryPrimitive::constant_acceleration(
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_vec3()?,
        ),
        3 => TrajectoryPrimitive::circular_arc(
            cursor.read_vec3()?,
            cursor.read_f64()?,
            cursor.read_f64()?,
            cursor.read_f64()?,
            cursor.read_f64()?,
        ),
        4 => TrajectoryPrimitive::cubic_hermite(
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_f64()?,
        ),
        _ => Err(IrError::InvalidBytecode {
            reason: "unknown TrajectoryPrimitive opcode",
        }),
    }
}

pub(crate) fn encode_sdf_node(out: &mut Vec<u8>, node: &SdfNode) {
    match node {
        SdfNode::Primitive(SdfPrimitive::Sphere { center, radius }) => {
            out.push(0);
            write_vec3(out, *center);
            write_f64(out, *radius);
        }
        SdfNode::Primitive(SdfPrimitive::Capsule { start, end, radius }) => {
            out.push(1);
            write_vec3(out, *start);
            write_vec3(out, *end);
            write_f64(out, *radius);
        }
        SdfNode::Union { a, b } => {
            out.push(2);
            encode_sdf_node(out, a);
            encode_sdf_node(out, b);
        }
        SdfNode::Intersection { a, b } => {
            out.push(3);
            encode_sdf_node(out, a);
            encode_sdf_node(out, b);
        }
        SdfNode::SmoothUnion { a, b, k } => {
            out.push(4);
            encode_sdf_node(out, a);
            encode_sdf_node(out, b);
            write_f64(out, *k);
        }
        SdfNode::Translate { child, offset } => {
            out.push(5);
            encode_sdf_node(out, child);
            write_vec3(out, *offset);
        }
        SdfNode::UniformScale { child, factor } => {
            out.push(6);
            encode_sdf_node(out, child);
            write_f64(out, *factor);
        }
        SdfNode::DomainScale { child, factor } => {
            out.push(7);
            encode_sdf_node(out, child);
            write_f64(out, *factor);
        }
        SdfNode::OutputScale { child, factor } => {
            out.push(8);
            encode_sdf_node(out, child);
            write_f64(out, *factor);
        }
        SdfNode::OpaqueWarp {
            child,
            explicit_bound,
        } => {
            out.push(9);
            encode_sdf_node(out, child);
            match explicit_bound {
                None => out.push(0),
                Some(bound) => {
                    out.push(1);
                    write_f64(out, bound.value());
                }
            }
        }
    }
}

pub(crate) fn decode_sdf_node(cursor: &mut ByteCursor<'_>) -> Result<SdfNode, IrError> {
    let op = cursor.read_u8()?;
    match op {
        0 => Ok(SdfNode::Primitive(SdfPrimitive::sphere(
            cursor.read_vec3()?,
            cursor.read_f64()?,
        )?)),
        1 => Ok(SdfNode::Primitive(SdfPrimitive::capsule(
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_f64()?,
        )?)),
        2 => Ok(SdfNode::Union {
            a: Box::new(decode_sdf_node(cursor)?),
            b: Box::new(decode_sdf_node(cursor)?),
        }),
        3 => Ok(SdfNode::Intersection {
            a: Box::new(decode_sdf_node(cursor)?),
            b: Box::new(decode_sdf_node(cursor)?),
        }),
        4 => Ok(SdfNode::SmoothUnion {
            a: Box::new(decode_sdf_node(cursor)?),
            b: Box::new(decode_sdf_node(cursor)?),
            k: cursor.read_f64()?,
        }),
        5..=8 => decode_sdf_unary(cursor, op),
        9 => decode_sdf_opaque_warp(cursor),
        _ => Err(IrError::InvalidBytecode {
            reason: "unknown SdfNode opcode",
        }),
    }
}

fn decode_sdf_unary(cursor: &mut ByteCursor<'_>, op: u8) -> Result<SdfNode, IrError> {
    let child = Box::new(decode_sdf_node(cursor)?);
    match op {
        5 => Ok(SdfNode::Translate {
            child,
            offset: cursor.read_vec3()?,
        }),
        6 => Ok(SdfNode::UniformScale {
            child,
            factor: cursor.read_f64()?,
        }),
        7 => Ok(SdfNode::DomainScale {
            child,
            factor: cursor.read_f64()?,
        }),
        _ => Ok(SdfNode::OutputScale {
            child,
            factor: cursor.read_f64()?,
        }),
    }
}

fn decode_sdf_opaque_warp(cursor: &mut ByteCursor<'_>) -> Result<SdfNode, IrError> {
    let child = Box::new(decode_sdf_node(cursor)?);
    let explicit_bound = match cursor.read_u8()? {
        0 => None,
        1 => Some(LipschitzBound::new(cursor.read_f64()?)?),
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "invalid OpaqueWarp explicit_bound tag",
            });
        }
    };
    Ok(SdfNode::OpaqueWarp {
        child,
        explicit_bound,
    })
}
