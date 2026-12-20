//! A `prodash::Progress` for tests: records every value set at a block boundary, keeps the
//! maximum, and sets a cancel flag once more than `after` values have been set.
#![allow(dead_code)]

use prodash::{messages::MessageLevel, progress::Id, progress::StepShared, Count, Progress, Unit};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

type Hook = Box<dyn Fn(usize, usize) -> bool + Send + Sync>;

pub struct Probe {
    step: StepShared,
    max: Option<usize>,
    pub seen: Arc<Mutex<Vec<usize>>>,
    flag: Arc<AtomicBool>,
    hook: Option<Hook>,
}

impl Probe {
    pub fn new() -> Probe {
        Probe {
            step: Arc::new(AtomicUsize::new(0)),
            max: None,
            seen: Arc::default(),
            flag: Arc::new(AtomicBool::new(false)),
            hook: None,
        }
    }

    /// Calls `f(n, step)` at the `n`th set (1-based); when it returns true the cancel flag
    /// is set.
    pub fn hooked(f: impl Fn(usize, usize) -> bool + Send + Sync + 'static) -> Probe {
        Probe {
            hook: Some(Box::new(f)),
            ..Probe::new()
        }
    }

    /// Cancels at the set after the first `after` ones (0: the first).
    pub fn cancelling(after: usize) -> Probe {
        Probe::hooked(move |n, _| n > after)
    }

    /// The cancel flag to pass to the conversion.
    pub fn flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.flag)
    }

    pub fn max(&self) -> Option<usize> {
        self.max
    }

    pub fn seen(&self) -> Vec<usize> {
        self.seen.lock().unwrap().clone()
    }
}

impl Count for Probe {
    fn set(&self, step: usize) {
        self.step.store(step, Ordering::Relaxed);
        let n = {
            let mut seen = self.seen.lock().unwrap();
            seen.push(step);
            seen.len()
        };
        if let Some(h) = &self.hook {
            if h(n, step) {
                self.flag.store(true, Ordering::Relaxed);
            }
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

impl Progress for Probe {
    fn init(&mut self, max: Option<usize>, _unit: Option<Unit>) {
        self.max = max;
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
