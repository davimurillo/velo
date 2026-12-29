//! VELO Modular Structured Concurrency Task Runtime Core (`VELO-SPEC-018`, M15).
//!
//! Pure `#![no_std]` zero-`unsafe` state machine governing:
//! - Default `FailFast` policy vs explicit `CollectAll`
//! - Immediate sibling cancellation propagation (`AbiStatus::TaskCancelled = 11`)
//! - Mandatory cleanup teardown tracking and secondary error preservation

#![no_std]

use velo_rt_abi::AbiStatus;

/// Structured task group failure policy (`FailFast` is mandatory default per VELO semantics).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskPolicy {
    #[default]
    FailFast = 0,
    CollectAll = 1,
}

impl TaskPolicy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FailFast => "fail_fast",
            Self::CollectAll => "collect_all",
        }
    }
}

/// Lifecycle state of an individual task within a `TaskGroup`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Pending = 0,
    Running = 1,
    Completed = 2,
    Cancelled = 3,
    Failed = 4,
}

/// Fixed-capacity `#![no_std]` structured task group state machine for deterministic
/// embedded, WASM, and native runtime verification.
#[derive(Debug)]
pub struct TaskGroupState<const MAX_ERRORS: usize> {
    policy: TaskPolicy,
    cancelled: bool,
    primary_error: Option<u32>,
    secondary_errors: [u32; MAX_ERRORS],
    secondary_len: usize,
    completed_count: u64,
    cancelled_count: u64,
    cleanup_count: u64,
}

impl<const MAX_ERRORS: usize> TaskGroupState<MAX_ERRORS> {
    pub const fn new(policy: TaskPolicy) -> Self {
        Self {
            policy,
            cancelled: false,
            primary_error: None,
            secondary_errors: [0; MAX_ERRORS],
            secondary_len: 0,
            completed_count: 0,
            cancelled_count: 0,
            cleanup_count: 0,
        }
    }

    pub const fn policy(&self) -> TaskPolicy {
        self.policy
    }

    pub const fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    /// Returns `true` if a pending sibling task should be skipped before starting.
    pub const fn should_skip_pending(&self) -> bool {
        matches!(self.policy, TaskPolicy::FailFast) && self.cancelled
    }

    pub fn record_skipped_cancelled(&mut self) {
        self.cancelled_count += 1;
        if self.primary_error.is_none() {
            self.primary_error = Some(AbiStatus::TaskCancelled as u32);
        }
    }

    pub fn record_completed(&mut self) {
        self.completed_count += 1;
    }

    pub fn record_task_error(&mut self, status: u32) {
        if self.primary_error.is_none() {
            self.primary_error = Some(status);
            if matches!(self.policy, TaskPolicy::FailFast) {
                self.cancelled = true;
            }
        } else if status == AbiStatus::TaskCancelled as u32 {
            self.cancelled_count += 1;
        } else if self.secondary_len < MAX_ERRORS {
            self.secondary_errors[self.secondary_len] = status;
            self.secondary_len += 1;
        }
    }

    pub fn record_cleanup_result(&mut self, err_status: Option<u32>) {
        self.cleanup_count += 1;
        if let Some(st) = err_status {
            if self.primary_error.is_none() {
                self.primary_error = Some(st);
            } else if self.secondary_len < MAX_ERRORS {
                self.secondary_errors[self.secondary_len] = st;
                self.secondary_len += 1;
            }
        }
    }

    pub const fn is_ok(&self) -> bool {
        self.primary_error.is_none()
    }

    pub const fn primary_error(&self) -> Option<u32> {
        self.primary_error
    }

    pub fn secondary_errors(&self) -> &[u32] {
        &self.secondary_errors[..self.secondary_len]
    }

    pub const fn completed_count(&self) -> u64 {
        self.completed_count
    }

    pub const fn cancelled_count(&self) -> u64 {
        self.cancelled_count
    }

    pub const fn cleanup_count(&self) -> u64 {
        self.cleanup_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_fail_fast_cancels_siblings_and_preserves_cleanup_secondary_errors() {
        let mut g = TaskGroupState::<8>::new(TaskPolicy::default());
        assert_eq!(g.policy(), TaskPolicy::FailFast);
        assert_eq!(g.policy().as_str(), "fail_fast");
        assert!(!g.should_skip_pending());

        // Task 0 succeeds, Task 1 fails (101), Task 2 is skipped as cancelled sibling
        g.record_completed();
        g.record_task_error(101);
        assert!(g.is_cancelled());
        assert!(g.should_skip_pending());
        g.record_skipped_cancelled();

        // Mandatory cleanup teardown runs for all 3 tasks; cleanups 1 & 2 return errors
        g.record_cleanup_result(None);
        g.record_cleanup_result(Some(201));
        g.record_cleanup_result(Some(202));

        assert!(!g.is_ok());
        assert_eq!(g.primary_error(), Some(101));
        assert_eq!(g.secondary_errors(), &[201, 202]);
        assert_eq!(g.completed_count(), 1);
        assert_eq!(g.cancelled_count(), 1);
        assert_eq!(g.cleanup_count(), 3);
    }

    #[test]
    fn collect_all_runs_all_tasks_and_preserves_secondary_task_errors() {
        let mut g = TaskGroupState::<8>::new(TaskPolicy::CollectAll);
        assert_eq!(g.policy().as_str(), "collect_all");

        g.record_task_error(5);
        assert!(!g.is_cancelled());
        assert!(!g.should_skip_pending());
        g.record_completed();
        g.record_task_error(12);

        assert_eq!(g.primary_error(), Some(5));
        assert_eq!(g.secondary_errors(), &[12]);
        assert_eq!(g.completed_count(), 1);
        assert_eq!(g.cancelled_count(), 0);
    }
}
