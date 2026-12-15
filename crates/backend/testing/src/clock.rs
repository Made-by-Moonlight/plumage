use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use plumage_backend_app::Clock;
use plumage_kernel::UnixMillis;

#[derive(Debug, Default)]
pub struct FixedClock(AtomicI64);

impl FixedClock {
    pub fn at(now: UnixMillis) -> Self {
        Self(AtomicI64::new(now.get()))
    }

    pub fn set(&self, now: UnixMillis) {
        self.0.store(now.get(), Ordering::SeqCst);
    }

    pub fn advance(&self, by: Duration) {
        self.set(self.now().plus(by));
    }
}

impl Clock for FixedClock {
    fn now(&self) -> UnixMillis {
        UnixMillis::new(self.0.load(Ordering::SeqCst))
    }
}
