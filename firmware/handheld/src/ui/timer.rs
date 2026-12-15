//! The timers of the UI thread: callbacks run from the UI's own loop, which sleeps until the next
//! one is due (GB-345; until then these were Slint's timers).

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimerMode {
    SingleShot,
    Repeated,
}

struct Entry {
    id: u64,
    due: Instant,
    /// The interval the timer was started with, and whether it starts again after it fires.
    interval: Duration,
    repeated: bool,
    /// None while the callback is running.
    callback: Option<Box<dyn FnMut()>>,
}

thread_local! {
    static TIMERS: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
}

fn add(interval: Duration, repeated: bool, callback: Box<dyn FnMut()>, now: Instant) -> u64 {
    let id = NEXT_ID.with(|n| n.replace(n.get() + 1));
    TIMERS.with(|t| t.borrow_mut().push(Entry { id, due: now + interval, interval, repeated, callback: Some(callback) }));
    id
}

fn remove(id: u64) {
    TIMERS.with(|t| t.borrow_mut().retain(|e| e.id != id));
}

/// A timer that can be started again and stopped; dropping it stops it.
#[derive(Default)]
pub struct Timer {
    id: Cell<Option<u64>>,
}

impl Timer {
    /// Start (again), with this callback from now on.
    pub fn start(&self, mode: TimerMode, interval: Duration, callback: impl FnMut() + 'static) {
        self.start_at(mode, interval, callback, Instant::now());
    }

    fn start_at(&self, mode: TimerMode, interval: Duration, callback: impl FnMut() + 'static, now: Instant) {
        self.stop();
        self.id.set(Some(add(interval, mode == TimerMode::Repeated, Box::new(callback), now)));
    }

    pub fn stop(&self) {
        if let Some(id) = self.id.take() {
            remove(id);
        }
    }

    /// Count the interval again from now, if the timer is running.
    pub fn restart(&self) {
        self.restart_at(Instant::now());
    }

    fn restart_at(&self, now: Instant) {
        let Some(id) = self.id.get() else { return };
        TIMERS.with(|t| {
            if let Some(entry) = t.borrow_mut().iter_mut().find(|e| e.id == id) {
                entry.due = now + entry.interval;
            }
        });
    }

    pub fn running(&self) -> bool {
        let Some(id) = self.id.get() else { return false };
        TIMERS.with(|t| t.borrow().iter().any(|e| e.id == id))
    }

    /// Run `callback` once after `delay`. (With an empty callback: have the UI's loop wake then.)
    pub fn single_shot(delay: Duration, callback: impl FnOnce() + 'static) {
        let mut callback = Some(callback);
        add(delay, false, Box::new(move || if let Some(f) = callback.take() { f() }), Instant::now());
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Run the callbacks that are due. A callback may start and stop timers, its own too.
pub fn update(now: Instant) {
    // Only what is due when the round begins: a timer started by a callback waits for the next.
    let due: Vec<u64> = TIMERS.with(|t| t.borrow().iter().filter(|e| e.due <= now).map(|e| e.id).collect());
    for id in due {
        let taken = TIMERS.with(|t| {
            let mut timers = t.borrow_mut();
            let entry = timers.iter_mut().find(|e| e.id == id)?;
            if entry.repeated {
                entry.due = now + entry.interval;
            }
            entry.callback.take()
        });
        let Some(mut callback) = taken else { continue };
        callback();
        TIMERS.with(|t| {
            let mut timers = t.borrow_mut();
            // Still there: the callback has not stopped it or started it anew (that is a new entry).
            if let Some(at) = timers.iter().position(|e| e.id == id) {
                if timers[at].repeated {
                    timers[at].callback = Some(callback);
                } else {
                    timers.remove(at);
                }
            }
        });
    }
}

/// How long until the next timer is due (zero if one is overdue); None without timers.
pub fn until_next(now: Instant) -> Option<Duration> {
    TIMERS.with(|t| t.borrow().iter().map(|e| e.due.saturating_duration_since(now)).min())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    const MS: Duration = Duration::from_millis(1);

    fn counter() -> (Rc<Cell<u32>>, impl FnMut() + 'static) {
        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        (count, move || c.set(c.get() + 1))
    }

    #[test]
    fn a_single_shot_runs_once_when_due() {
        let t0 = Instant::now();
        let timer = Timer::default();
        let (count, f) = counter();
        timer.start_at(TimerMode::SingleShot, 100 * MS, f, t0);
        assert!(timer.running());
        assert_eq!(until_next(t0 + 30 * MS), Some(70 * MS));
        update(t0 + 99 * MS);
        assert_eq!(count.get(), 0);
        update(t0 + 100 * MS);
        update(t0 + 500 * MS);
        assert_eq!(count.get(), 1);
        assert!(!timer.running());
        assert_eq!(until_next(t0 + 500 * MS), None);
    }

    #[test]
    fn a_repeated_timer_runs_every_interval_until_stopped() {
        let t0 = Instant::now();
        let timer = Timer::default();
        let (count, f) = counter();
        timer.start_at(TimerMode::Repeated, 100 * MS, f, t0);
        update(t0 + 100 * MS);
        update(t0 + 150 * MS);
        update(t0 + 200 * MS);
        assert_eq!(count.get(), 2);
        assert_eq!(until_next(t0 + 250 * MS), Some(50 * MS));
        timer.stop();
        update(t0 + 900 * MS);
        assert_eq!(count.get(), 2);
        assert_eq!(until_next(t0 + 900 * MS), None);
    }

    #[test]
    fn starting_again_replaces_the_callback_and_restart_counts_anew() {
        let t0 = Instant::now();
        let timer = Timer::default();
        let (first, f) = counter();
        let (second, g) = counter();
        timer.start_at(TimerMode::SingleShot, 100 * MS, f, t0);
        timer.start_at(TimerMode::SingleShot, 100 * MS, g, t0 + 50 * MS);
        update(t0 + 120 * MS);
        assert_eq!((first.get(), second.get()), (0, 0));
        timer.restart_at(t0 + 140 * MS);
        update(t0 + 200 * MS);
        assert_eq!(second.get(), 0);
        update(t0 + 240 * MS);
        assert_eq!((first.get(), second.get()), (0, 1));
    }

    #[test]
    fn a_dropped_timer_does_not_run_and_an_overdue_one_is_due_now() {
        let t0 = Instant::now();
        let (count, f) = counter();
        {
            let timer = Timer::default();
            timer.start_at(TimerMode::SingleShot, 10 * MS, f, t0);
            assert_eq!(until_next(t0 + 50 * MS), Some(Duration::ZERO));
        }
        update(t0 + 50 * MS);
        assert_eq!(count.get(), 0);
    }

    #[test]
    fn a_callback_may_start_its_own_timer_again() {
        let t0 = Instant::now();
        let timer = Rc::new(Timer::default());
        let (count, mut f) = counter();
        let again = timer.clone();
        let (inner, g) = counter();
        let mut g = Some(g);
        timer.start_at(
            TimerMode::SingleShot,
            10 * MS,
            move || {
                f();
                if let Some(g) = g.take() {
                    again.start_at(TimerMode::SingleShot, 10 * MS, g, t0 + 10 * MS);
                }
            },
            t0,
        );
        update(t0 + 10 * MS);
        assert_eq!((count.get(), inner.get()), (1, 0));
        assert!(timer.running());
        update(t0 + 20 * MS);
        assert_eq!((count.get(), inner.get()), (1, 1));
        assert!(!timer.running());
    }

    #[test]
    fn a_single_shot_without_a_handle_runs_once() {
        let (count, mut f) = counter();
        Timer::single_shot(Duration::ZERO, move || f());
        update(Instant::now() + MS);
        update(Instant::now() + 2 * MS);
        assert_eq!(count.get(), 1);
    }
}
