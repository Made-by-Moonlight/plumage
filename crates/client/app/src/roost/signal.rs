use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use super::trouble::Trouble;

/// What a pause came to for one plume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rest {
    Quiet,
    /// Something could not be ended. The keeper goes on trying.
    Stuck(String),
    /// It was asked to carry on first.
    Resumed,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    #[default]
    Run,
    Pause,
    /// Remove the plume. Only stopping the roost comes before that.
    Leave,
    Stop,
}

/// What is known about the removal of a plume.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum Farewell {
    #[default]
    Going,
    /// A person has to hear this now. The keeper goes on trying.
    Stuck(Trouble),
    Gone,
}

/// What may be running for the plume, as far as the keeper knows.
#[derive(Debug, Default, PartialEq, Eq)]
enum Running {
    #[default]
    Unknown,
    Nothing,
    Stuck(String),
}

#[derive(Debug, Default, Clone, Copy)]
struct Closed {
    intake: bool,
    design: bool,
}

#[derive(Debug, Default)]
struct State {
    order: Order,
    running: Running,
    again: bool,
    closed: Closed,
    ended: bool,
    farewell: Farewell,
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
        self.change(|state| state.order = Order::Stop);
    }

    pub fn try_again(&self) {
        self.change(|state| state.again = true);
    }

    /// Asking again tries again at once.
    pub fn leave(&self) {
        self.change(|state| {
            if state.order != Order::Stop {
                state.order = Order::Leave;
            }
            if let Farewell::Stuck(_) = state.farewell {
                state.farewell = Farewell::Going;
            }
            state.again = true;
        });
    }

    /// Answers every ask so far. One that comes later wants another try.
    pub fn trying(&self) {
        self.change(|state| state.again = false);
    }

    /// A failure does not answer someone who asked after that try began. The next try does.
    pub fn tell(&self, farewell: Farewell) {
        self.change(|state| {
            let is_stale = state.again && farewell != Farewell::Gone;
            if !is_stale {
                state.farewell = farewell;
            }
        });
    }

    /// Ready once there is something to say about the removal, or nobody works on it any more.
    pub async fn farewell(&self) -> Farewell {
        self.until(|state| state.farewell != Farewell::Going || state.ended)
            .await;
        self.state().farewell.clone()
    }

    pub fn order(&self) -> Order {
        self.state().order
    }

    /// Asking again tries again if something could not be ended.
    pub fn pause(&self) {
        self.change(|state| {
            if state.order == Order::Run {
                state.order = Order::Pause;
            }
            if let (Running::Stuck(_), false) = (&state.running, state.ended) {
                state.running = Running::Unknown;
            }
            state.again = true;
        });
    }

    pub fn resume(&self) {
        self.change(|state| {
            if state.order == Order::Pause {
                state.order = Order::Run;
            }
            state.again = true;
        });
    }

    /// Closing it lets what the plume holds finish, and keeps it from taking anything new.
    pub fn set_intake_closed(&self, closed: bool) {
        self.change(|state| {
            if state.closed.intake != closed {
                state.closed.intake = closed;
                state.again = true;
            }
        });
    }

    pub fn intake_closed(&self) -> bool {
        self.state().closed.intake
    }

    /// Closing it lets the designer finish the answer it writes, and keeps it from starting one.
    pub fn set_design_closed(&self, closed: bool) {
        self.change(|state| {
            if state.closed.design != closed {
                state.closed.design = closed;
                state.again = true;
            }
        });
    }

    pub fn design_closed(&self) -> bool {
        self.state().closed.design
    }

    pub fn paused(&self) -> bool {
        self.state().order == Order::Pause
    }

    /// Called before anything is started for the plume. `false` means that nothing may be.
    pub fn may_start(&self) -> bool {
        let mut state = self.state();
        let may = state.order == Order::Run;
        if may {
            state.running = Running::Unknown;
        }
        may
    }

    /// Says what was left of the plume's last session: nothing, or why it could not be ended.
    pub fn cleared(&self, stuck: Option<String>) {
        self.change(|state| state.running = stuck.map_or(Running::Nothing, Running::Stuck));
    }

    /// Ready once it is known what a pause came to.
    pub async fn rested(&self) -> Rest {
        self.until(|state| {
            state.running != Running::Unknown || state.order == Order::Run || state.ended
        })
        .await;
        let state = self.state();
        match (&state.running, state.order) {
            (_, Order::Run) => Rest::Resumed,
            (Running::Nothing, Order::Pause | Order::Leave | Order::Stop) => Rest::Quiet,
            (Running::Stuck(why), Order::Pause | Order::Leave | Order::Stop) => {
                Rest::Stuck(why.clone())
            }
            (Running::Unknown, Order::Pause | Order::Leave | Order::Stop) => {
                Rest::Stuck("its keeper ended unexpectedly".to_owned())
            }
        }
    }

    pub fn has_ended(&self) {
        self.change(|state| state.ended = true);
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
        self.until(|state| state.order == Order::Stop).await;
    }

    /// Ready when what runs has to end, be it for a pause or for good.
    pub async fn halt_asked(&self) {
        self.until(|state| state.order != Order::Run).await;
    }

    pub async fn resumed(&self) {
        self.until(|state| state.order != Order::Pause).await;
    }

    /// Runs this until something has to end. Once a halt is asked for, it is not even begun.
    pub async fn unless_halted<F: Future>(&self, work: F) -> Option<F::Output> {
        match race(self.halt_asked(), work).await {
            First::Left(()) => None,
            First::Right(output) => Some(output),
        }
    }

    /// For a keeper that acts on this order: ready when there is another one, too.
    pub async fn anything_asked(&self, known: Order) {
        self.until(|state| std::mem::take(&mut state.again) || state.order != known)
            .await;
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

    use super::{Asks, Farewell, First, Order, Rest, Trouble, race};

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
        let mut waiting = pin!(asks.anything_asked(Order::Run));
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Pending);
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Pending);
        asks.try_again();
        assert_eq!(woken.0.load(Ordering::SeqCst), 1);
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Ready(()));
        assert_eq!(poll(asks.anything_asked(Order::Run)), Poll::Pending);
        asks.stop();
        assert_eq!(poll(asks.anything_asked(Order::Run)), Poll::Ready(()));
        assert_eq!(poll(asks.stop_asked()), Poll::Ready(()));
    }

    #[test]
    fn a_pause_ends_what_runs_and_lets_nothing_begin() {
        let asks = Asks::default();
        assert!(asks.may_start());
        assert_eq!(poll(asks.unless_halted(ready(1))), Poll::Ready(Some(1)));
        asks.pause();
        assert!(asks.paused() && !asks.may_start());
        assert_eq!(poll(asks.rested()), Poll::Pending);
        assert_eq!(poll(asks.unless_halted(ready(1))), Poll::Ready(None));
        asks.cleared(Some("[7]".to_owned()));
        let stuck = Rest::Stuck("[7]".to_owned());
        assert_eq!(poll(asks.rested()), Poll::Ready(stuck));
        asks.pause();
        assert_eq!(poll(asks.rested()), Poll::Pending, "asked to try again");
        asks.cleared(None);
        asks.pause();
        assert_eq!(poll(asks.rested()), Poll::Ready(Rest::Quiet));
        assert_eq!(poll(asks.resumed()), Poll::Pending);
        asks.resume();
        assert_eq!(poll(asks.resumed()), Poll::Ready(()));
        assert_eq!(poll(asks.rested()), Poll::Ready(Rest::Resumed));
        assert!(asks.may_start());
    }

    #[test]
    fn a_plume_with_nothing_running_is_paused_at_once() {
        let asks = Asks::default();
        asks.cleared(None);
        asks.pause();
        assert_eq!(poll(asks.rested()), Poll::Ready(Rest::Quiet));
    }

    #[test]
    fn stopping_outlasts_a_pause_and_a_lost_keeper_is_not_called_quiet() {
        let asks = Asks::default();
        asks.stop();
        asks.pause();
        asks.resume();
        assert!(asks.order() == Order::Stop && !asks.may_start());
        assert_eq!(poll(asks.rested()), Poll::Pending);
        asks.has_ended();
        assert!(matches!(poll(asks.rested()), Poll::Ready(Rest::Stuck(_))));
    }

    #[test]
    fn leaving_outlasts_a_pause_but_not_a_stop_and_asking_again_wants_a_new_answer() {
        let asks = Asks::default();
        assert!(asks.may_start());
        asks.leave();
        assert_eq!(poll(asks.anything_asked(Order::Run)), Poll::Ready(()));
        asks.pause();
        asks.resume();
        assert!(asks.order() == Order::Leave && !asks.may_start());
        assert_eq!(poll(asks.resumed()), Poll::Ready(()));
        assert_eq!(poll(asks.rested()), Poll::Pending);
        assert_eq!(poll(asks.farewell()), Poll::Pending);
        let stuck = Farewell::Stuck(Trouble::Unsaved("no space".to_owned()));
        asks.leave();
        asks.tell(stuck.clone());
        assert_eq!(poll(asks.farewell()), Poll::Pending);
        asks.trying();
        asks.tell(stuck.clone());
        assert_eq!(poll(asks.farewell()), Poll::Ready(stuck));
        asks.leave();
        assert_eq!(poll(asks.farewell()), Poll::Pending);
        asks.cleared(None);
        assert_eq!(poll(asks.rested()), Poll::Ready(Rest::Quiet));
        asks.tell(Farewell::Gone);
        asks.leave();
        assert_eq!(poll(asks.farewell()), Poll::Ready(Farewell::Gone));
        asks.stop();
        asks.leave();
        assert_eq!(asks.order(), Order::Stop);
    }

    #[test]
    fn a_keeper_notices_that_it_was_paused_or_resumed_meanwhile() {
        let asks = Asks::default();
        asks.pause();
        assert_eq!(poll(asks.anything_asked(Order::Pause)), Poll::Ready(()));
        assert_eq!(poll(asks.anything_asked(Order::Pause)), Poll::Pending);
        assert_eq!(poll(asks.anything_asked(Order::Run)), Poll::Ready(()));
    }
}
