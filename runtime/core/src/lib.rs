//! VELO Core Runtime module (VELO-SPEC-007).

#![no_std]

pub use velo_rt_abi::{AbiStatus, VELO_ABI_VERSION};

/// Returns the active runtime ABI version.
pub const fn runtime_abi_version() -> u32 {
    VELO_ABI_VERSION
}
