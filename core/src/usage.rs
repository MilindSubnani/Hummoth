// how much internet the app has used, counted where songs, covers, clips and pages arrive

use std::sync::atomic::{AtomicU64, Ordering};

static TAKEN: AtomicU64 = AtomicU64::new(0);

pub fn add(bytes: usize) {
    TAKEN.fetch_add(bytes as u64, Ordering::Relaxed);
}

// what arrived since the last time this was asked
pub fn take() -> u64 {
    TAKEN.swap(0, Ordering::Relaxed)
}
