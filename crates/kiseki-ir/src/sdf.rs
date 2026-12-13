//! Minimal 3D SDF primitives, combinators, and mandatory Lipschitz bound validation.

use crate::error::IrError;
use crate::math::Vec3;

/// Validated positive, finite upper Lipschitz constant `L` for a 3D SDF field.
///
/// This type deliberately does not implement `Default` so callers can never
/// silently assume `L = 1.0`.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct LipschitzBound(f64);

impl LipschitzBound {
    /// Creates a validated upper Lipschitz bound (`finite` and `> 0.0`).
    pub fn new(value: f64) -> Result<Self, IrError> {
        if !value.is_finite() || value <= 0.0 {
            return Err(IrError::InvalidLipschitzBound {
                value,
                context: "LipschitzBound::new",
            });
        }
        Ok(Self(value))
    }

    /// Returns the validated positive upper Lipschitz constant.
    pub const fn value(self) -> f64 {
        self.0
    }

    /// Returns the tighter conservative upper bound for `min` / `max` / `smooth_min`: `max(self, other)`.
    pub fn max(self, other: Self) -> Self {
        Self(self.0.max(other.0))
    }

    /// Scales the upper bound by a positive finite multiplier.
    pub fn scale(self, factor: f64, context: &'static str) -> Result<Self, IrError> {
        if !factor.is_finite() || factor <= 0.0 {
            return Err(IrError::InvalidLipschitzBound {
                value: factor,
                context,
            });
        }
        let scaled = self.0 * factor;
        if !scaled.is_finite() || scaled <= 0.0 {
            return Err(IrError::InvalidLipschitzBound {
                value: scaled,
                context,
            });
        }
        Ok(Self(scaled))
    }
}

/// Minimal exact 3D SDF primitives with statically provable unit Lipschitz constant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SdfPrimitive {
    /// Sphere centered at `center` with positive `radius`.
    Sphere {
        /// Sphere center in local or world coordinates.
        center: Vec3,
        /// Strictly positive radius.
        radius: f64,
    },
    /// Capsule (swept sphere) along line segment `[start, end]` with positive `radius`.
    Capsule {
        /// Segment start endpoint.
        start: Vec3,
        /// Segment end endpoint.
        end: Vec3,
        /// Strictly positive capsule radius.
        radius: f64,
    },
}

impl SdfPrimitive {
    /// Constructs a validated `Sphere` primitive.
    pub fn sphere(center: Vec3, radius: f64) -> Result<Self, IrError> {
        if !center.is_finite() {
            return Err(IrError::InvalidGeometry {
                primitive: "Sphere",
                reason: "center must be finite",
            });
        }
        if !radius.is_finite() || radius <= 0.0 {
            return Err(IrError::InvalidGeometry {
                primitive: "Sphere",
                reason: "radius must be finite and > 0",
            });
        }
        Ok(Self::Sphere { center, radius })
    }

    /// Constructs a validated `Capsule` primitive.
    pub fn capsule(start: Vec3, end: Vec3, radius: f64) -> Result<Self, IrError> {
        if !start.is_finite() || !end.is_finite() {
            return Err(IrError::InvalidGeometry {
                primitive: "Capsule",
                reason: "endpoints must be finite",
            });
        }
        if !radius.is_finite() || radius <= 0.0 {
            return Err(IrError::InvalidGeometry {
                primitive: "Capsule",
                reason: "radius must be finite and > 0",
            });
        }
        Ok(Self::Capsule { start, end, radius })
    }

    /// Validates primitive parameters and returns its statically proven Lipschitz bound.
    ///
    /// Both `Sphere` and `Capsule` are exact Euclidean distance fields, so their
    /// gradient norm is bounded by `1.0` everywhere.
    pub fn derive_lipschitz_bound(&self) -> Result<LipschitzBound, IrError> {
        match *self {
            Self::Sphere { center, radius } => {
                Self::sphere(center, radius)?;
                LipschitzBound::new(1.0)
            }
            Self::Capsule { start, end, radius } => {
                Self::capsule(start, end, radius)?;
                LipschitzBound::new(1.0)
            }
        }
    }
}

/// Composable 3D SDF expression tree with static or explicit Lipschitz bound propagation.
#[derive(Clone, Debug, PartialEq)]
pub enum SdfNode {
    /// Exact analytical primitive (`Sphere` or `Capsule`).
    Primitive(SdfPrimitive),
    /// CSG union (`min(a, b)`): upper bound is `max(L_a, L_b)`.
    Union {
        /// First operand.
        a: Box<SdfNode>,
        /// Second operand.
        b: Box<SdfNode>,
    },
    /// CSG intersection (`max(a, b)`): upper bound is `max(L_a, L_b)`.
    Intersection {
        /// First operand.
        a: Box<SdfNode>,
        /// Second operand.
        b: Box<SdfNode>,
    },
    /// Polynomial smooth union (`smin_k(a, b)`) with smoothing radius `k > 0`:
    /// upper bound is `max(L_a, L_b)` because the blend weights form a convex combination.
    SmoothUnion {
        /// First operand.
        a: Box<SdfNode>,
        /// Second operand.
        b: Box<SdfNode>,
        /// Positive smoothing radius `k`.
        k: f64,
    },
    /// Rigid translation (isometry): preserves the child's upper Lipschitz bound.
    Translate {
        /// Child SDF expression.
        child: Box<SdfNode>,
        /// Translation offset vector.
        offset: Vec3,
    },
    /// Uniform compensated scaling `factor * child(p / factor)` with `factor > 0`:
    /// preserves the child's upper Lipschitz bound.
    UniformScale {
        /// Child SDF expression.
        child: Box<SdfNode>,
        /// Strictly positive uniform scale factor.
        factor: f64,
    },
    /// Uncompensated domain scaling `child(p / factor)` with `factor > 0`:
    /// multiplies the child's upper Lipschitz bound by `1 / factor`.
    DomainScale {
        /// Child SDF expression.
        child: Box<SdfNode>,
        /// Strictly positive domain scale factor.
        factor: f64,
    },
    /// Output scaling `factor * child(p)` with `factor > 0`:
    /// multiplies the child's upper Lipschitz bound by `factor`.
    OutputScale {
        /// Child SDF expression.
        child: Box<SdfNode>,
        /// Strictly positive output multiplier.
        factor: f64,
    },
    /// Non-analytical or opaque domain deformation whose Lipschitz bound cannot be
    /// derived statically unless an explicit conservative bound is supplied.
    OpaqueWarp {
        /// Child SDF expression.
        child: Box<SdfNode>,
        /// Author-supplied conservative upper Lipschitz bound for the warped field.
        explicit_bound: Option<LipschitzBound>,
    },
}

impl SdfNode {
    /// Derives and validates a conservative upper Lipschitz bound for this SDF tree.
    ///
    /// Fails with a typed [`IrError`] if any parameter is invalid or if a sub-expression
    /// lacks a provable or explicitly declared bound.
    pub fn derive_lipschitz_bound(&self) -> Result<LipschitzBound, IrError> {
        match self {
            Self::Primitive(primitive) => primitive.derive_lipschitz_bound(),
            Self::Union { a, b } | Self::Intersection { a, b } => {
                let la = a.derive_lipschitz_bound()?;
                let lb = b.derive_lipschitz_bound()?;
                Ok(la.max(lb))
            }
            Self::SmoothUnion { a, b, k } => {
                if !k.is_finite() || *k <= 0.0 {
                    return Err(IrError::UnprovableLipschitzBound {
                        operator: "SmoothUnion",
                        reason: "smoothing radius k must be finite and > 0",
                    });
                }
                let la = a.derive_lipschitz_bound()?;
                let lb = b.derive_lipschitz_bound()?;
                Ok(la.max(lb))
            }
            Self::Translate { child, offset } => {
                if !offset.is_finite() {
                    return Err(IrError::InvalidGeometry {
                        primitive: "Translate",
                        reason: "translation offset must be finite",
                    });
                }
                child.derive_lipschitz_bound()
            }
            Self::UniformScale { child, factor } => {
                if !factor.is_finite() || *factor <= 0.0 {
                    return Err(IrError::InvalidLipschitzBound {
                        value: *factor,
                        context: "UniformScale",
                    });
                }
                child.derive_lipschitz_bound()
            }
            Self::DomainScale { child, factor } => {
                if !factor.is_finite() || *factor <= 0.0 {
                    return Err(IrError::InvalidLipschitzBound {
                        value: *factor,
                        context: "DomainScale",
                    });
                }
                let child_bound = child.derive_lipschitz_bound()?;
                child_bound.scale(1.0 / *factor, "DomainScale")
            }
            Self::OutputScale { child, factor } => {
                let child_bound = child.derive_lipschitz_bound()?;
                child_bound.scale(*factor, "OutputScale")
            }
            Self::OpaqueWarp {
                child,
                explicit_bound,
            } => {
                // Validate the child subtree even when an explicit bound is supplied.
                let _child_bound = child.derive_lipschitz_bound()?;
                explicit_bound.ok_or(IrError::UnprovableLipschitzBound {
                    operator: "OpaqueWarp",
                    reason: "missing explicit conservative Lipschitz bound",
                })
            }
        }
    }

    /// Validates this SDF expression and pairs it with its proven upper Lipschitz bound.
    pub fn validate(self) -> Result<ValidatedSdf, IrError> {
        let bound = self.derive_lipschitz_bound()?;
        Ok(ValidatedSdf { node: self, bound })
    }
}

/// An [`SdfNode`] paired with its statically verified or explicitly declared [`LipschitzBound`].
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedSdf {
    node: SdfNode,
    bound: LipschitzBound,
}

impl ValidatedSdf {
    /// Returns the validated SDF expression tree.
    pub const fn node(&self) -> &SdfNode {
        &self.node
    }

    /// Returns the proven conservative upper Lipschitz bound.
    pub const fn lipschitz_bound(&self) -> LipschitzBound {
        self.bound
    }
}
