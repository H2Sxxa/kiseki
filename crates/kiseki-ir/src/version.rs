//! Schema, program headers, and compile-time limits shared across crate boundaries.

use core::fmt;

use crate::error::IrError;

/// The numeric components of the `kiseki-ir` Cargo package version.
pub const CURRENT_SCHEMA_VERSION: SchemaVersion = SchemaVersion {
    major: schema_component(env!("CARGO_PKG_VERSION_MAJOR")),
    minor: schema_component(env!("CARGO_PKG_VERSION_MINOR")),
    patch: schema_component(env!("CARGO_PKG_VERSION_PATCH")),
};

const fn schema_component(value: &str) -> u16 {
    match u16::from_str_radix(value, 10) {
        Ok(component) => component,
        Err(_) => panic!("kiseki-ir package version component must fit in a .kir u16 field"),
    }
}

/// Canonical maximum allowed anchor parent-chain depth.
///
/// Enforced statically by `kiseki-dsl` and dynamically by `kiseki-core`
/// so anchor-chain evaluation remains strictly bounded.
pub const MAX_ANCHOR_DEPTH: u16 = 8;

/// Validates that an anchor chain depth does not exceed [`MAX_ANCHOR_DEPTH`].
pub fn validate_anchor_depth(depth: u16) -> Result<(), IrError> {
    if depth <= MAX_ANCHOR_DEPTH {
        Ok(())
    } else {
        Err(IrError::AnchorDepthExceeded {
            depth,
            max_depth: MAX_ANCHOR_DEPTH,
        })
    }
}

/// Version of the compiled simulation schema.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SchemaVersion {
    /// Major version; incompatible changes require an increment.
    pub major: u16,
    /// Minor version for backward-compatible additions.
    pub minor: u16,
    /// Patch version for non-semantic corrections.
    pub patch: u16,
}

impl SchemaVersion {
    /// Creates a new schema version triple.
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Validates that a program with this schema version can be loaded by a runtime
    /// supporting `expected`.
    ///
    /// Incompatible major versions are rejected atomically.
    pub fn validate_compatible_with(self, expected: SchemaVersion) -> Result<(), IrError> {
        if self.major == expected.major {
            Ok(())
        } else {
            Err(IrError::IncompatibleSchema {
                expected_major: expected.major,
                found: self,
            })
        }
    }
}

impl fmt::Display for SchemaVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Versioned header at the start of a compiled `.kir` program.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProgramHeader {
    /// Schema version required to load the payload.
    pub schema: SchemaVersion,
    /// Length of the encoded bytecode payload in bytes.
    pub bytecode_len: u32,
}

impl ProgramHeader {
    /// Creates a new versioned program header.
    pub const fn new(schema: SchemaVersion, bytecode_len: u32) -> Self {
        Self {
            schema,
            bytecode_len,
        }
    }

    /// Validates this header against the loader's supported schema version.
    pub fn validate_against(&self, supported: SchemaVersion) -> Result<(), IrError> {
        self.schema.validate_compatible_with(supported)
    }
}
