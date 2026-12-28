//! VELO Modular Memory Runtime (VELO-SPEC-007, VELO-SPEC-008).
//!
//! Allocator contracts and arena/heap foundations (progressive implementation).

#![no_std]

/// Allocation policy tag defined by VELO memory architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllocationDomain {
    Stack,
    OwnedHeap,
    SharedHeap,
    Arena,
}
