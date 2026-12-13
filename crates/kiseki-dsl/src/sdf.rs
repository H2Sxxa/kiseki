//! Static SDF lowering and compile-time Lipschitz validation.

use kiseki_ir::{LipschitzBound, SdfNode, SdfPrimitive, ValidatedSdf, Vec3};

use crate::ast::SdfExpr;
use crate::error::DslError;

/// Lowers a parsed [`SdfExpr`] into a statically validated [`ValidatedSdf`],
/// rejecting invalid parameters or unprovable Lipschitz bounds at compile time.
pub fn lower_and_validate_sdf(expr: &SdfExpr) -> Result<ValidatedSdf, DslError> {
    let node = lower_sdf_node(expr)?;
    Ok(node.validate()?)
}

/// Computes a conservative bounding radius for an [`SdfExpr`] centered at local origin.
pub fn conservative_bounding_radius(expr: &SdfExpr) -> f64 {
    match expr {
        SdfExpr::Sphere { radius } => radius.max(0.0),
        SdfExpr::Capsule { start, end, radius } => {
            let max_end = vec3_len(*start).max(vec3_len(*end));
            max_end + radius.max(0.0)
        }
        SdfExpr::Union { a, b } | SdfExpr::SmoothUnion { a, b, .. } => {
            conservative_bounding_radius(a).max(conservative_bounding_radius(b))
        }
        SdfExpr::DomainScale { child, factor } => {
            conservative_bounding_radius(child) * factor.abs().max(1.0)
        }
        SdfExpr::OutputScale { child, .. } | SdfExpr::Warp { child, .. } => {
            conservative_bounding_radius(child)
        }
    }
}

fn lower_sdf_node(expr: &SdfExpr) -> Result<SdfNode, DslError> {
    match expr {
        SdfExpr::Sphere { radius } => Ok(SdfNode::Primitive(SdfPrimitive::sphere(
            Vec3::ZERO,
            *radius,
        )?)),
        SdfExpr::Capsule { start, end, radius } => Ok(SdfNode::Primitive(SdfPrimitive::capsule(
            *start, *end, *radius,
        )?)),
        SdfExpr::Union { a, b } => Ok(SdfNode::Union {
            a: Box::new(lower_sdf_node(a)?),
            b: Box::new(lower_sdf_node(b)?),
        }),
        SdfExpr::SmoothUnion { a, b, k } => Ok(SdfNode::SmoothUnion {
            a: Box::new(lower_sdf_node(a)?),
            b: Box::new(lower_sdf_node(b)?),
            k: *k,
        }),
        SdfExpr::DomainScale { child, factor } => Ok(SdfNode::DomainScale {
            child: Box::new(lower_sdf_node(child)?),
            factor: *factor,
        }),
        SdfExpr::OutputScale { child, factor } => Ok(SdfNode::OutputScale {
            child: Box::new(lower_sdf_node(child)?),
            factor: *factor,
        }),
        SdfExpr::Warp {
            child,
            explicit_bound,
        } => {
            let bound = match explicit_bound {
                None => None,
                Some(val) => Some(LipschitzBound::new(*val)?),
            };
            Ok(SdfNode::OpaqueWarp {
                child: Box::new(lower_sdf_node(child)?),
                explicit_bound: bound,
            })
        }
    }
}

fn vec3_len(v: Vec3) -> f64 {
    (v.x * v.x + v.y * v.y + v.z * v.z).sqrt()
}
