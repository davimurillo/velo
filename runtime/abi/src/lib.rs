//! VELO Runtime ABI contract definitions (VELO-SPEC-007, VELO-ADR-006).
//!
//! Versioned ABI constants shared between the compiler codegen and modular runtime.

#![no_std]

/// Major ABI version for VELO 0.4.
pub const VELO_ABI_MAJOR: u16 = 0;
/// Minor ABI version for VELO 0.4.
pub const VELO_ABI_MINOR: u16 = 4;
/// Patch ABI version for VELO 0.4.
pub const VELO_ABI_PATCH: u16 = 0;

/// Packed ABI version integer: `(major << 16) | (minor << 8) | patch`.
pub const VELO_ABI_VERSION: u32 =
    ((VELO_ABI_MAJOR as u32) << 16) | ((VELO_ABI_MINOR as u32) << 8) | (VELO_ABI_PATCH as u32);

/// Stable ABI status codes returned across runtime boundaries.
/// Codes `0..=12` are frozen from `VELO_ABI_V0_1..V0_3`; new codes are strictly additive.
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
    IndexOutOfBounds = 9,
    UnwrapNone = 10,
    TaskCancelled = 11,
    TaskFailed = 12,
    NotFound = 13,
    PermissionDenied = 14,
    OutOfMemory = 15,
    ProcessFailed = 16,
    InvalidUtf8 = 17,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_version_is_v0_4_0_and_preserves_prior_codes() {
        assert_eq!(VELO_ABI_VERSION, 0x0000_0400);
        assert_eq!(AbiStatus::Ok as u32, 0);
        assert_eq!(AbiStatus::IoError as u32, 8);
        assert_eq!(AbiStatus::IndexOutOfBounds as u32, 9);
        assert_eq!(AbiStatus::UnwrapNone as u32, 10);
        assert_eq!(AbiStatus::TaskCancelled as u32, 11);
        assert_eq!(AbiStatus::TaskFailed as u32, 12);
        assert_eq!(AbiStatus::NotFound as u32, 13);
        assert_eq!(AbiStatus::PermissionDenied as u32, 14);
        assert_eq!(AbiStatus::OutOfMemory as u32, 15);
        assert_eq!(AbiStatus::ProcessFailed as u32, 16);
        assert_eq!(AbiStatus::InvalidUtf8 as u32, 17);
    }
}
