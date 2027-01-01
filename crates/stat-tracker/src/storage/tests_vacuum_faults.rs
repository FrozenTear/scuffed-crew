//! Test only: make one step of a clean-up fail, for one data dir.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    /// The copy misses one row.
    LoseRow,
    /// The swap fails before the first rename.
    Swap,
    /// The store does not open again.
    Reopen,
}

#[derive(Default)]
struct Plan {
    faults: Vec<Fault>,
    free_bytes: Option<u64>,
}

static PLANS: Mutex<BTreeMap<PathBuf, Plan>> = Mutex::new(BTreeMap::new());

fn with<T>(data_dir: &Path, f: impl FnOnce(&mut Plan) -> T) -> T {
    let mut plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    f(plans.entry(data_dir.to_path_buf()).or_default())
}

/// The next time this step runs in `data_dir`, it fails. Once per call.
pub(super) fn arm(data_dir: &Path, fault: Fault) {
    with(data_dir, |plan| plan.faults.push(fault));
}

pub(super) fn set_free_bytes(data_dir: &Path, free: u64) {
    with(data_dir, |plan| plan.free_bytes = Some(free));
}

pub(super) fn take(data_dir: &Path, fault: Fault) -> bool {
    with(data_dir, |plan| {
        let at = plan.faults.iter().position(|f| *f == fault);
        at.map(|at| plan.faults.remove(at)).is_some()
    })
}

pub(super) fn free_bytes(data_dir: &Path) -> Option<u64> {
    with(data_dir, |plan| plan.free_bytes)
}
