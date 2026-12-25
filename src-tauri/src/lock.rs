//! Keeps saved env files out of sight until Touch ID or the Mac password says who is asking.
//!
//! This guards the window. Collecting goes on while locked, so the encryption key stays loaded.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::SeqCst};

const IDLE_MS: i64 = 5 * 60 * 1000;

pub struct Lock {
    locked: AtomicBool,
    last_used: AtomicI64,
    /// Held while the system asks, so two questions never overlap.
    pub asking: Mutex<()>,
}

impl Lock {
    pub fn new(locked: bool, now_ms: i64) -> Self {
        Lock {
            locked: AtomicBool::new(locked),
            last_used: AtomicI64::new(now_ms),
            asking: Mutex::new(()),
        }
    }

    pub fn is_locked(&self) -> bool {
        self.locked.load(SeqCst)
    }

    pub fn lock(&self) {
        self.locked.store(true, SeqCst);
    }

    pub fn unlock(&self, now_ms: i64) {
        self.used(now_ms);
        self.locked.store(false, SeqCst);
    }

    /// Call when the person does something, not when a file changes in the background.
    pub fn used(&self, now_ms: i64) {
        self.last_used.store(now_ms, SeqCst);
    }

    /// Takes the clock time, which goes on while the Mac sleeps.
    pub fn is_idle(&self, now_ms: i64) -> bool {
        now_ms - self.last_used.load(SeqCst) >= IDLE_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_idle_after_five_minutes_without_use() {
        let minute = 60_000;
        let lock = Lock::new(false, 0);
        lock.used(3 * minute);
        assert!(!lock.is_idle(7 * minute));
        assert!(lock.is_idle(8 * minute));
        lock.lock();
        assert!(lock.is_locked());
        lock.unlock(20 * minute);
        assert!(!lock.is_locked() && !lock.is_idle(21 * minute));
    }
}
