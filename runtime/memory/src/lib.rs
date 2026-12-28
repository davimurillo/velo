//! VELO Modular Memory Runtime (VELO-SPEC-007, VELO-SPEC-008, VELO-SPEC-013).
//!
//! Provides deterministic `#![no_std]` allocation domain definitions, a zero-`unsafe`
//! bump arena allocator, and geometric growth sizing for Owned Heap buffers.

#![no_std]

/// Allocation policy tag defined by VELO memory architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllocationDomain {
    Stack,
    OwnedHeap,
    SharedHeap,
    Arena,
}

/// Deterministic allocation errors returned by VELO allocators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllocError {
    OutOfMemory,
    InvalidAlignment,
    CapacityOverflow,
}

/// Computes deterministic geometric Owned Heap growth (`min 4`, doubling, overflow-checked).
pub const fn next_capacity(current: usize, needed: usize) -> Result<usize, AllocError> {
    if needed <= current {
        return Ok(current);
    }
    let mut cap = if current < 4 { 4 } else { current };
    while cap < needed {
        match cap.checked_mul(2) {
            Some(doubled) => cap = doubled,
            None => return Err(AllocError::CapacityOverflow),
        }
    }
    Ok(cap)
}

/// Deterministic fixed-buffer bump arena allocator (`#![no_std]`, zero `unsafe`).
#[derive(Debug)]
pub struct BumpArena<'a> {
    buffer: &'a mut [u8],
    offset: usize,
}

impl<'a> BumpArena<'a> {
    pub fn new(buffer: &'a mut [u8]) -> Self {
        Self { buffer, offset: 0 }
    }

    pub const fn used(&self) -> usize {
        self.offset
    }

    pub const fn capacity(&self) -> usize {
        self.buffer.len()
    }

    pub const fn remaining(&self) -> usize {
        self.buffer.len() - self.offset
    }

    /// Resets the arena cursor to zero, reclaiming all arena allocations in O(1).
    pub fn reset(&mut self) {
        self.offset = 0;
    }

    /// Allocates an aligned mutable byte slice inside the arena buffer.
    pub fn alloc_slice(&mut self, size: usize, align: usize) -> Result<&mut [u8], AllocError> {
        if align == 0 || !align.is_power_of_two() {
            return Err(AllocError::InvalidAlignment);
        }
        let mask = align - 1;
        let aligned = self
            .offset
            .checked_add(mask)
            .ok_or(AllocError::CapacityOverflow)?
            & !mask;
        let end = aligned
            .checked_add(size)
            .ok_or(AllocError::CapacityOverflow)?;
        if end > self.buffer.len() {
            return Err(AllocError::OutOfMemory);
        }
        self.offset = end;
        Ok(&mut self.buffer[aligned..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bump_arena_allocates_aligned_slices_and_resets() {
        let mut backing = [0u8; 64];
        let mut arena = BumpArena::new(&mut backing);
        let a = arena.alloc_slice(5, 4).unwrap();
        assert_eq!(a.len(), 5);
        assert_eq!(arena.used(), 5);

        let b = arena.alloc_slice(16, 8).unwrap();
        assert_eq!(b.len(), 16);
        assert_eq!(arena.used(), 24); // aligned 5 -> 8, +16 = 24

        assert_eq!(arena.alloc_slice(48, 8), Err(AllocError::OutOfMemory));
        assert_eq!(arena.alloc_slice(8, 3), Err(AllocError::InvalidAlignment));

        arena.reset();
        assert_eq!(arena.used(), 0);
        assert_eq!(arena.remaining(), 64);
    }

    #[test]
    fn geometric_growth_matches_owned_heap_policy() {
        assert_eq!(next_capacity(0, 1), Ok(4));
        assert_eq!(next_capacity(4, 5), Ok(8));
        assert_eq!(next_capacity(8, 20), Ok(32));
        assert_eq!(next_capacity(16, 10), Ok(16));
    }
}
