//! One epoch clock per runtime, shared by loaded models and their instances.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use wasmtime::{Engine, Store};

const TICK: Duration = Duration::from_millis(10);
pub const DEFAULT_EXECUTION_TIMEOUT: Duration = Duration::from_secs(30);

struct Clock {
    hand: Arc<(Mutex<Hand>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

/// What the thread of a [`Clock`] does.
#[derive(Default)]
struct Hand {
    /// Whether the thread ends, once the clock is dropped.
    stopped: bool,
    /// Whether the time of the machine no longer advances the epochs, which only
    /// [`ExecutionClock::advance`] does then.
    manual: bool,
}

impl Drop for Clock {
    fn drop(&mut self) {
        let (hand, wake) = &*self.hand;
        hand.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stopped = true;
        wake.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Clone)]
pub(crate) struct Execution {
    // Keeping the clock alive also keeps the epoch-enabled engine interruptible when the
    // Runtime or LoadedModel that created an instance has already been dropped.
    clock: Arc<Clock>,
    /// The engines whose epochs the clock advances: the one of the runtime, and the one of its
    /// steppers once it is made (`Execution::register`, of the feature `native`).
    engines: Arc<Mutex<Vec<Engine>>>,
    pub timeout: Option<Duration>,
}

impl Execution {
    pub fn new(engine: &Engine) -> std::io::Result<Self> {
        let hand = Arc::new((Mutex::new(Hand::default()), Condvar::new()));
        let held = hand.clone();
        let engines = Arc::new(Mutex::new(vec![engine.clone()]));
        let ticked = engines.clone();
        let thread = std::thread::Builder::new()
            .name("sbmlsim-epochs".into())
            .spawn(move || {
                let (hand, wake) = &*held;
                let mut state = hand
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                while !state.stopped {
                    let (guard, elapsed) = wake
                        .wait_timeout(state, TICK)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state = guard;
                    if elapsed.timed_out() && !state.manual {
                        tick(&ticked, 1);
                    }
                }
            })?;
        Ok(Self {
            clock: Arc::new(Clock {
                hand,
                thread: Some(thread),
            }),
            engines,
            timeout: Some(DEFAULT_EXECUTION_TIMEOUT),
        })
    }

    /// Advances the epochs of `engine` as well, so the deadlines of its stores hold.
    #[cfg(feature = "native")]
    pub fn register(&self, engine: &Engine) {
        self.engines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(engine.clone());
    }

    pub fn begin<T>(&self, store: &mut Store<T>) {
        let ticks = self.timeout.map_or(u64::MAX / 2, |timeout| {
            timeout
                .as_nanos()
                .div_ceil(TICK.as_nanos())
                .min((u64::MAX / 2 - 1) as u128) as u64
                + 1
        });
        store.set_epoch_deadline(ticks);
    }

    /// Takes the epochs off the time of the machine, see [`ExecutionClock`].
    pub fn manual(&self) -> ExecutionClock {
        self.clock
            .hand
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .manual = true;
        ExecutionClock {
            engines: Arc::downgrade(&self.engines),
        }
    }
}

/// Advances the epochs of `engines` by `ticks`.
fn tick(engines: &Mutex<Vec<Engine>>, ticks: u64) {
    let engines = engines
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for _ in 0..ticks {
        for engine in engines.iter() {
            engine.increment_epoch();
        }
    }
}

/// The clock of the execution deadlines of a runtime once it no longer follows the time of the
/// machine ([`crate::Runtime::manual_execution_clock`]): the time of the deadlines of the
/// runtime and of everything it made passes only by [`ExecutionClock::advance`].
///
/// A test of the deadlines drives them this way: a call which a busy machine holds back for
/// longer than its deadline does not run past it, and the time between two calls passes at
/// once instead of in a sleep.
///
/// The clock keeps nothing alive: once the runtime and everything it made are dropped, it
/// advances nothing.
#[derive(Clone)]
pub struct ExecutionClock {
    engines: std::sync::Weak<Mutex<Vec<Engine>>>,
}

impl ExecutionClock {
    /// Lets `by` pass for the deadlines, in steps of the clock (10 ms), rounded up, one epoch
    /// of every engine at a time: a call which runs when its deadline has passed is
    /// interrupted at its next check.
    pub fn advance(&self, by: Duration) {
        let ticks = by.as_nanos().div_ceil(TICK.as_nanos());
        if let Some(engines) = self.engines.upgrade() {
            tick(&engines, u64::try_from(ticks).unwrap_or(u64::MAX));
        }
    }
}
