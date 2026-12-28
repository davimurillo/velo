//! VELO Modular I/O Runtime (VELO-SPEC-007).
//!
//! Capability-gated I/O boundary contracts.

#![no_std]

/// I/O capability descriptor required under VELO Default Deny.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoCapability {
    Stdout,
    Stderr,
    Stdin,
}
