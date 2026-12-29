//! Lock-free progress counters shared between a worker and the UI.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// A flag the UI raises to ask a worker to stop early.
#[derive(Default)]
pub struct Cancel(AtomicBool);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Relaxed)
    }
}

/// A share of the whole job.
///
/// How many folders a scan will meet is unknown up front, so work is measured by splitting: the
/// root holds the whole [`Weight::WHOLE`], and every folder divides its share between itself and
/// its subfolders. Integer arithmetic makes the shares add up to exactly 100%.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Weight(u64);

impl Weight {
    pub const WHOLE: Weight = Weight(1 << 62);

    /// Splits into `(own share, share per child)`.
    pub fn split(self, children: usize) -> (Weight, Weight) {
        let children = children as u64;
        let per_child = self.0 / (children + 1);
        (Weight(self.0 - per_child * children), Weight(per_child))
    }

    /// Takes a part away, or what is left if that is less, and returns it.
    pub fn take(&mut self, part: Weight) -> Weight {
        let taken = part.0.min(self.0);
        self.0 -= taken;
        Weight(taken)
    }

    /// Divides everything among `parts`. Returns `(remainder, share per part)`.
    pub fn divide(self, parts: usize) -> (Weight, Weight) {
        let per_part = self.0.checked_div(parts as u64).unwrap_or(0);
        (Weight(self.0 - per_part * parts as u64), Weight(per_part))
    }
}

#[derive(Default)]
pub struct ScanProgress {
    pub cancel: Cancel,
    files: AtomicU64,
    bytes: AtomicU64,
    done: AtomicU64,
}

impl ScanProgress {
    pub fn files(&self) -> u64 {
        self.files.load(Relaxed)
    }

    pub fn bytes(&self) -> u64 {
        self.bytes.load(Relaxed)
    }

    /// Completed share of the scan, from 0 to 1. Never decreases.
    pub fn fraction(&self) -> f32 {
        (self.done.load(Relaxed) as f64 / Weight::WHOLE.0 as f64) as f32
    }

    pub(crate) fn add_folder(&self, files: u64, bytes: u64, weight: Weight) {
        self.files.fetch_add(files, Relaxed);
        self.bytes.fetch_add(bytes, Relaxed);
        self.done.fetch_add(weight.0, Relaxed);
    }
}

/// Progress of a deletion, counted in files so that one huge folder still moves the bar.
#[derive(Default)]
pub struct DeleteProgress {
    pub cancel: Cancel,
    total: u64,
    done: AtomicU64,
}

impl DeleteProgress {
    pub fn new(total: u64) -> Self {
        Self { total, ..Self::default() }
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn done(&self) -> u64 {
        self.done.load(Relaxed)
    }

    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        (self.done() as f64 / self.total as f64).min(1.0) as f32
    }

    pub(crate) fn add(&self, files: u64) {
        self.done.fetch_add(files, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitting_loses_nothing() {
        for children in [0, 1, 3, 7, 1000] {
            let (own, each) = Weight::WHOLE.split(children);
            assert_eq!(own.0 + each.0 * children as u64, Weight::WHOLE.0);
            let (rest, each) = Weight::WHOLE.divide(children);
            assert_eq!(rest.0 + each.0 * children as u64, Weight::WHOLE.0);
        }
    }
}
