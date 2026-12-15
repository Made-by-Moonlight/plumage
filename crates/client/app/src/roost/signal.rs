use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

#[derive(Debug, Default)]
struct State {
    stop: bool,
    again: bool,
    ended: bool,
    waiting: Vec<Waker>,
}

/// What others ask of a running keeper, and how they learn that it ended.
#[derive(Debug, Default)]
pub struct Asks(Mutex<State>);

impl Asks {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state();
        change(&mut state);
        let waiting = std::mem::take(&mut state.waiting);
        drop(state);
        waiting.into_iter().for_each(Waker::wake);
    }

    pub fn stop(&self) {
        self.change(|state| state.stop = true);
    }

    pub fn try_again(&self) {
        self.change(|state| state.again = true);
    }

    pub fn has_ended(&self) {
        self.change(|state| state.ended = true);
    }

    pub fn stopping(&self) -> bool {
        self.state().stop
    }

    async fn until(&self, ready: impl Fn(&mut State) -> bool + Send) {
        poll_fn(|context: &mut Context<'_>| {
            let mut state = self.state();
            if ready(&mut state) {
                return Poll::Ready(());
            }
            let waker = context.waker();
            if !state.waiting.iter().any(|known| known.will_wake(waker)) {
                state.waiting.push(waker.clone());
            }
            Poll::Pending
        })
        .await;
    }

    pub async fn stop_asked(&self) {
        self.until(|state| state.stop).await;
    }

    pub async fn anything_asked(&self) {
        self.until(|state| std::mem::take(&mut state.again) || state.stop)
            .await;
    }

    pub async fn ended(&self) {
        self.until(|state| state.ended).await;
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum First<A, B> {
    Left(A),
    Right(B),
}

/// Runs both until one is done and drops the other. If both are done, the left one counts.
pub async fn race<A: Future, B: Future>(left: A, right: B) -> First<A::Output, B::Output> {
    let (mut left, mut right) = (pin!(left), pin!(right));
    poll_fn(|context| {
        if let Poll::Ready(output) = left.as_mut().poll(context) {
            return Poll::Ready(First::Left(output));
        }
        right.as_mut().poll(context).map(First::Right)
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::future::{Future, pending, ready};
    use std::pin::pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Wake, Waker};

    use super::{Asks, First, race};

    #[derive(Default)]
    struct Woken(AtomicUsize);

    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn poll<F: Future>(future: F) -> Poll<F::Output> {
        pin!(future).poll(&mut Context::from_waker(Waker::noop()))
    }

    #[test]
    fn the_first_to_finish_wins_and_a_tie_goes_left() {
        assert_eq!(
            poll(race(ready(1), ready(2))),
            Poll::Ready(First::Left::<_, i32>(1))
        );
        assert_eq!(
            poll(race(pending::<i32>(), ready(2))),
            Poll::Ready(First::Right(2))
        );
        assert_eq!(
            poll(race(pending::<i32>(), pending::<i32>())),
            Poll::Pending
        );
    }

    #[test]
    fn asking_wakes_who_waits_and_trying_again_counts_once() {
        let (asks, woken) = (Asks::default(), Arc::new(Woken::default()));
        let waker = Waker::from(woken.clone());
        let mut context = Context::from_waker(&waker);
        let mut waiting = pin!(asks.anything_asked());
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Pending);
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Pending);
        asks.try_again();
        assert_eq!(woken.0.load(Ordering::SeqCst), 1);
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Ready(()));
        assert_eq!(poll(asks.anything_asked()), Poll::Pending);
        asks.stop();
        assert_eq!(poll(asks.anything_asked()), Poll::Ready(()));
        assert_eq!(poll(asks.stop_asked()), Poll::Ready(()));
    }
}
