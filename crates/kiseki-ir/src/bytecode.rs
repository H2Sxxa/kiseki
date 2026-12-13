//! Stable bytecode-level identifiers shared by compiler and runtime.

use crate::error::IrError;

/// Magic bytes at the start of a compiled `.kir` program.
pub const KIR_MAGIC: [u8; 4] = *b"KIR\0";

/// Validates that a 4-byte prefix matches [`KIR_MAGIC`].
pub fn validate_magic(found: [u8; 4]) -> Result<(), IrError> {
    if found == KIR_MAGIC {
        Ok(())
    } else {
        Err(IrError::InvalidMagic {
            expected: KIR_MAGIC,
            found,
        })
    }
}
