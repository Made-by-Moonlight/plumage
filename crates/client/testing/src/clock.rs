use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use plumage_client_app::Clock;
use plumage_kernel::UnixMillis;

#[derive(Debug)]
struct Time {
    now: UnixMillis,
    sleepers: Vec<(UnixMillis, Waker)>,
}

#[derive(Debug, Clone)]
pub struct FakeClock(Arc<Mutex<Time>>);

impl Default for FakeClock {
    fn default() -> Self {
        Self::at(UnixMillis::new(0))
    }
}

struct Woken(AtomicBool);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl FakeClock {
    pub fn at(now: UnixMillis) -> Self {
        Self(Arc::new(Mutex::new(Time {
            now,
            sleepers: Vec::new(),
        })))
    }

    fn time(&self) -> MutexGuard<'_, Time> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set(&self, now: UnixMillis) {
        let mut time = self.time();
        time.now = now;
        let (due, waiting) = std::mem::take(&mut time.sleepers)
            .into_iter()
            .partition(|(until, _)| *until <= now);
        time.sleepers = waiting;
        drop(time);
        let due: Vec<(UnixMillis, Waker)> = due;
        for (_, waker) in due {
            waker.wake();
        }
    }

    fn skip_to_the_next_sleeper(&self) -> bool {
        let next = self.time().sleepers.iter().map(|(until, _)| *until).min();
        next.is_some_and(|next| {
            self.set(next);
            true
        })
    }

    pub fn run<F: Future>(&self, future: F) -> Option<F::Output> {
        let woken = Arc::new(Woken(AtomicBool::new(false)));
        let waker = Waker::from(Arc::clone(&woken));
        let mut context = Context::from_waker(&waker);
        let mut future = pin!(future);
        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
                return Some(output);
            }
            if !woken.0.swap(false, Ordering::SeqCst) && !self.skip_to_the_next_sleeper() {
                return None;
            }
        }
    }
}

impl Clock for FakeClock {
    fn now(&self) -> UnixMillis {
        self.time().now
    }

    fn sleep(&self, duration: Duration) -> impl Future<Output = ()> + Send {
        let until = self.now().plus(duration);
        poll_fn(move |context| {
            let mut time = self.time();
            if time.now >= until {
                return Poll::Ready(());
            }
            time.sleepers.push((until, context.waker().clone()));
            Poll::Pending
        })
    }
}
