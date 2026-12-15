use std::time::{SystemTime, UNIX_EPOCH};

use plumage_backend_app::Clock;
use plumage_kernel::UnixMillis;

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> UnixMillis {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
            });
        UnixMillis::new(since_epoch)
    }
}
