// SPDX-License-Identifier: MIT OR Apache-2.0
//! A [`prodash::Progress`] that calls a function: the bridge for a caller that has a callback
//! (a C function, a GUI, a percent printer) and not a progress tree.
//!
//! The conversions set the done count on the thread that called them, at the block
//! boundaries, then read their cancel flag; [`FnProgress`] calls `f(done, total)` from `set`
//! and sets the flag when it returns `false`. Worker threads count through the shared counter
//! (`Count::counter`) without calling `f`.

use prodash::{messages::MessageLevel, progress::Id, progress::StepShared, Count, Progress, Unit};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Calls a function at every progress step; see the [module](self).
pub struct FnProgress<'a, F> {
    step: StepShared,
    max: Option<usize>,
    cancel: &'a AtomicBool,
    f: F,
}

impl<'a, F: Fn(u64, u64) -> bool + Send + Sync> FnProgress<'a, F> {
    /// `f(done, total)` is called at every step with the samples done and the total per
    /// channel (`total` is `done` until the conversion has set it). When it returns `false`,
    /// `cancel` is set, which the conversion reads right after.
    pub fn new(cancel: &'a AtomicBool, f: F) -> FnProgress<'a, F> {
        FnProgress {
            step: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            max: None,
            cancel,
            f,
        }
    }
}

impl<F: Fn(u64, u64) -> bool + Send + Sync> Count for FnProgress<'_, F> {
    fn set(&self, step: usize) {
        self.step.store(step, Ordering::Relaxed);
        let total = self.max.unwrap_or(step);
        if !(self.f)(step as u64, total as u64) {
            self.cancel.store(true, Ordering::Relaxed);
        }
    }
    fn step(&self) -> usize {
        self.step.load(Ordering::Relaxed)
    }
    fn inc_by(&self, n: usize) {
        self.step.fetch_add(n, Ordering::Relaxed);
    }
    fn counter(&self) -> StepShared {
        Arc::clone(&self.step)
    }
}

impl<F: Fn(u64, u64) -> bool + Send + Sync> Progress for FnProgress<'_, F> {
    fn init(&mut self, max: Option<usize>, _unit: Option<Unit>) {
        self.max = max;
    }
    fn set_max(&mut self, max: Option<usize>) -> Option<usize> {
        std::mem::replace(&mut self.max, max)
    }
    fn max(&self) -> Option<usize> {
        self.max
    }
    fn set_name(&mut self, _name: String) {}
    fn name(&self) -> Option<String> {
        None
    }
    fn id(&self) -> Id {
        prodash::progress::UNKNOWN
    }
    fn message(&self, _level: MessageLevel, _message: String) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn calls_f_and_sets_the_flag_on_false() {
        let cancel = AtomicBool::new(false);
        let calls = AtomicU64::new(0);
        let mut p = FnProgress::new(&cancel, |done, total| {
            assert_eq!(total, 100);
            calls.fetch_add(1, Ordering::Relaxed);
            done < 50
        });
        p.init(Some(100), None);
        p.set(10);
        assert!(!cancel.load(Ordering::Relaxed));
        p.set(60);
        assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        p.counter().fetch_add(5, Ordering::Relaxed);
        assert_eq!(p.step(), 65);
    }
}
