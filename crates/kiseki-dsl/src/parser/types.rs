//! Compile-time parameter and `let` type annotations (`num`, `vec3`, `color`, `shot`,
//! `behavior`, `emitter`, `sdf`, `trajectory`, `asset`, `anchor`, `material`, `tag`, `list<T>`, `any`).

use std::fmt;

use kiseki_ir::BindingKind;

use crate::error::DslError;
use crate::parser::EvalEnv;
use crate::parser::const_expr::ConstVal;

/// Static compile-time type annotation for `.dmk` parameters, `fn` signatures, and `let` bindings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TypeSpec {
    /// Any compile-time value (equivalent to omitting the type annotation).
    Any,
    /// Scalar floating-point number (`ConstVal::Scalar`).
    Num,
    /// 3D vector (`ConstVal::Vec3`).
    Vec3,
    /// Linear RGBA color (`ConstVal::Color`).
    Color,
    /// Resolved shot blueprint/instance (`ConstVal::Shot`).
    Shot,
    /// Resolved behavior value (`ConstVal::Behavior`).
    Behavior,
    /// Resolved emitter (`ConstVal::Emitter`).
    Emitter,
    /// 3D SDF hitbox expression (`ConstVal::Sdf`).
    Sdf,
    /// Closed-form trajectory expression (`ConstVal::Trajectory`).
    Trajectory,
    /// Host-declared `extern { asset { ... } }` symbol.
    Asset,
    /// Host-declared `extern { anchor { ... } }` symbol.
    Anchor,
    /// Host-declared `extern { material { ... } }` symbol.
    Material,
    /// Host-declared `extern { tag { ... } }` symbol.
    Tag,
    /// Homogeneous or untyped compile-time list (`list<T>` or bare `list`).
    List(Box<TypeSpec>),
}

impl TypeSpec {
    /// Parses a `.dmk` type expression such as `num`, `color`, `shot`, `tag`, `list`, or `list<vec3>`.
    pub(crate) fn parse(raw: &str, line: usize) -> Result<Self, DslError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DslError::Parse {
                line,
                message: "expected type name after ':'".to_owned(),
            });
        }
        match trimmed {
            "any" => Ok(Self::Any),
            "num" => Ok(Self::Num),
            "vec3" => Ok(Self::Vec3),
            "color" => Ok(Self::Color),
            "shot" => Ok(Self::Shot),
            "behavior" => Ok(Self::Behavior),
            "emitter" => Ok(Self::Emitter),
            "sdf" => Ok(Self::Sdf),
            "trajectory" => Ok(Self::Trajectory),
            "asset" => Ok(Self::Asset),
            "anchor" => Ok(Self::Anchor),
            "material" => Ok(Self::Material),
            "tag" => Ok(Self::Tag),
            "list" => Ok(Self::List(Box::new(Self::Any))),
            _ => {
                if let Some(inner) = trimmed
                    .strip_prefix("list<")
                    .and_then(|s| s.strip_suffix('>'))
                {
                    let elem = Self::parse(inner, line)?;
                    return Ok(Self::List(Box::new(elem)));
                }
                Err(DslError::Parse {
                    line,
                    message: format!(
                        "unknown type '{trimmed}' (expected one of: num, vec3, color, shot, behavior, emitter, sdf, trajectory, asset, anchor, material, tag, list<T>, any)"
                    ),
                })
            }
        }
    }

    /// Returns `true` for host-bound `extern` symbol types (`asset`, `anchor`, `material`, `tag`).
    pub(crate) const fn is_extern_symbol(&self) -> bool {
        matches!(
            self,
            Self::Asset | Self::Anchor | Self::Material | Self::Tag
        )
    }

    /// Returns `true` for types valid in pure `fn` parameters and return annotations.
    pub(crate) const fn is_fn_compatible(&self) -> bool {
        matches!(self, Self::Any | Self::Num | Self::Vec3)
    }
}

impl fmt::Display for TypeSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Any => f.write_str("any"),
            Self::Num => f.write_str("num"),
            Self::Vec3 => f.write_str("vec3"),
            Self::Color => f.write_str("color"),
            Self::Shot => f.write_str("shot"),
            Self::Behavior => f.write_str("behavior"),
            Self::Emitter => f.write_str("emitter"),
            Self::Sdf => f.write_str("sdf"),
            Self::Trajectory => f.write_str("trajectory"),
            Self::Asset => f.write_str("asset"),
            Self::Anchor => f.write_str("anchor"),
            Self::Material => f.write_str("material"),
            Self::Tag => f.write_str("tag"),
            Self::List(inner) => match inner.as_ref() {
                Self::Any => f.write_str("list"),
                other => write!(f, "list<{other}>"),
            },
        }
    }
}

/// Returns a human-readable type name for any [`ConstVal`].
pub(crate) fn const_val_type_name(val: &ConstVal) -> &'static str {
    match val {
        ConstVal::Scalar(_) => "num",
        ConstVal::Vec3(_) => "vec3",
        ConstVal::Color(_) => "color",
        ConstVal::Shot(_) => "shot",
        ConstVal::Behavior(_) => "behavior",
        ConstVal::Emitter(_) => "emitter",
        ConstVal::Symbol(_) => "symbol",
        ConstVal::Fn(_) => "fn",
        ConstVal::List(_) => "list",
        ConstVal::Sdf(_) => "sdf",
        ConstVal::Trajectory(_) => "trajectory",
    }
}

/// Validates that `val` satisfies `expected`, including `extern` symbol membership and recursive
/// `list<T>` element types.
pub(crate) fn validate_val_type(
    val: &ConstVal,
    expected: &TypeSpec,
    context: &str,
    env: &EvalEnv<'_>,
    line: usize,
) -> Result<(), DslError> {
    match expected {
        TypeSpec::Any => Ok(()),
        TypeSpec::Num if matches!(val, ConstVal::Scalar(_)) => Ok(()),
        TypeSpec::Vec3 if matches!(val, ConstVal::Vec3(_)) => Ok(()),
        TypeSpec::Color if matches!(val, ConstVal::Color(_)) => Ok(()),
        TypeSpec::Shot if matches!(val, ConstVal::Shot(_)) => Ok(()),
        TypeSpec::Behavior if matches!(val, ConstVal::Behavior(_)) => Ok(()),
        TypeSpec::Emitter if matches!(val, ConstVal::Emitter(_)) => Ok(()),
        TypeSpec::Sdf if matches!(val, ConstVal::Sdf(_)) => Ok(()),
        TypeSpec::Trajectory if matches!(val, ConstVal::Trajectory(_)) => Ok(()),
        TypeSpec::Asset => match val {
            ConstVal::Symbol(sym) => {
                if env
                    .bindings
                    .iter()
                    .any(|b| b.kind == BindingKind::Asset && b.symbol == *sym)
                {
                    Ok(())
                } else {
                    Err(DslError::UnknownAsset {
                        name: sym.clone(),
                        line,
                    })
                }
            }
            _ => Err(type_mismatch_err(expected, val, context, line)),
        },
        TypeSpec::Anchor => match val {
            ConstVal::Symbol(sym) => {
                if env
                    .bindings
                    .iter()
                    .any(|b| b.kind == BindingKind::Anchor && b.symbol == *sym)
                {
                    Ok(())
                } else {
                    Err(DslError::UnknownAnchor {
                        name: sym.clone(),
                        line,
                    })
                }
            }
            _ => Err(type_mismatch_err(expected, val, context, line)),
        },
        TypeSpec::Material => match val {
            ConstVal::Symbol(sym) => {
                if env
                    .bindings
                    .iter()
                    .any(|b| b.kind == BindingKind::Material && b.symbol == *sym)
                {
                    Ok(())
                } else {
                    Err(DslError::Parse {
                        line,
                        message: format!(
                            "undeclared material binding '{sym}' for {context} (declare 'extern {{ material {{ {sym} }} }}')"
                        ),
                    })
                }
            }
            _ => Err(type_mismatch_err(expected, val, context, line)),
        },
        TypeSpec::Tag => match val {
            ConstVal::Symbol(sym) => {
                if env.required_tags.iter().any(|t| t == sym) {
                    Ok(())
                } else {
                    Err(DslError::UnknownTag {
                        name: sym.clone(),
                        line,
                    })
                }
            }
            _ => Err(type_mismatch_err(expected, val, context, line)),
        },
        TypeSpec::List(elem_ty) => match val {
            ConstVal::List(items) => {
                if !matches!(elem_ty.as_ref(), TypeSpec::Any) {
                    for (idx, item) in items.iter().enumerate() {
                        let elem_ctx = format!("{context}[{idx}]");
                        validate_val_type(item, elem_ty, &elem_ctx, env, line)?;
                    }
                }
                Ok(())
            }
            _ => Err(type_mismatch_err(expected, val, context, line)),
        },
        _ => Err(type_mismatch_err(expected, val, context, line)),
    }
}

fn type_mismatch_err(expected: &TypeSpec, actual: &ConstVal, context: &str, line: usize) -> DslError {
    match actual {
        ConstVal::Symbol(sym) => DslError::Parse {
            line,
            message: format!(
                "type mismatch for {context}: expected '{expected}', found unknown identifier '{sym}'"
            ),
        },
        _ => DslError::Parse {
            line,
            message: format!(
                "type mismatch for {context}: expected '{expected}', found '{}'",
                const_val_type_name(actual)
            ),
        },
    }
}
