//! VELO Runtime ABI contract definitions (VELO-SPEC-007).
//!
//! Versioned ABI constants shared between the compiler codegen and modular runtime.

#![no_std]

/// Major ABI version for VELO 0.1.
pub const VELO_ABI_MAJOR: u16 = 0;
/// Minor ABI version for VELO 0.1.
pub const VELO_ABI_MINOR: u16 = 1;
/// Patch ABI version for VELO 0.1.
pub const VELO_ABI_PATCH: u16 = 0;

/// Packed ABI version integer: `(major << 16) | (minor << 8) | patch`.
pub const VELO_ABI_VERSION: u32 =
    ((VELO_ABI_MAJOR as u32) << 16) | ((VELO_ABI_MINOR as u32) << 8) | (VELO_ABI_PATCH as u32);

/// Stable ABI status codes returned across runtime boundaries.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbiStatus {
    Ok = 0,
    Overflow = 1,
    DivisionByZero = 2,
    NonTerminatingDivision = 3,
    InvalidScale = 4,
    InvalidFormat = 5,
    CurrencyMismatch = 6,
    AssertionFailed = 7,
    IoError = 8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_version_is_v0_1_0() {
        assert_eq!(VELO_ABI_VERSION, 0x0000_0100);
    }
}
