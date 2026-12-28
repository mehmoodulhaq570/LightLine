//! Which of the window's timers run, so they can wait while a dialog is up.
//!
//! While a dialog is up the window handles nothing but its answer (ask.rs).
//! A timer's own handler is what stops it, so one that came due then would
//! keep firing until the answer, waking LightLine for nothing. It is stopped
//! instead, and started again after the answer.

use super::*;

/// The soonest a timer comes due (`USER_TIMER_MINIMUM` on Windows).
pub(super) const SOONEST_MS: u32 = 10;

#[derive(Debug, PartialEq, Eq)]
struct Running {
    id: Timer,
    /// None: not a running timer but its work, asked for once from another
    /// thread (`Waker::wake_timer`).
    ms: Option<u32>,
    waiting: bool,
}

#[derive(Debug)]
struct Timers(Vec<Running>);

impl Timers {
    /// Timer `id` was started, or restarted, every `ms` milliseconds.
    fn started(&mut self, id: Timer, ms: u32) {
        self.stopped(id);
        self.0.push(Running {
            id,
            ms: Some(ms),
            waiting: false,
        });
    }

    fn stopped(&mut self, id: Timer) {
        self.0.retain(|timer| timer.id != id);
    }

    /// Timer `id` came due while a dialog is up: it waits for the answer.
    fn wait(&mut self, id: Timer) {
        match self.0.iter_mut().find(|timer| timer.id == id) {
            Some(timer) => timer.waiting = true,
            None => self.0.push(Running {
                id,
                ms: None,
                waiting: true,
            }),
        }
    }

    /// The timers that waited, which wait no more.
    fn take_waiting(&mut self) -> Vec<(Timer, Option<u32>)> {
        let waiting = self
            .0
            .iter()
            .filter(|timer| timer.waiting)
            .map(|timer| (timer.id, timer.ms))
            .collect();
        self.0.retain(|timer| !timer.waiting);
        waiting
    }
}

thread_local! {
    // The window's thread starts, stops and handles all of them.
    static TIMERS: RefCell<Timers> = const { RefCell::new(Timers(Vec::new())) };
}

impl Win {
    /// Starts (or restarts) timer `id`, due every `ms` milliseconds until
    /// `kill_timer`. Only for something that is moving or waiting: LightLine
    /// never keeps a timer running while idle.
    pub(super) fn set_timer(self, id: Timer, ms: u32) {
        TIMERS.with_borrow_mut(|timers| timers.started(id, ms));
        self.start_timer(id, ms);
    }

    pub(super) fn kill_timer(self, id: Timer) {
        TIMERS.with_borrow_mut(|timers| timers.stopped(id));
        self.stop_timer(id);
    }

    /// Timer `id` came due while a dialog is up: it stops until
    /// `resume_timers`.
    pub(super) fn pause_timer(self, id: Timer) {
        TIMERS.with_borrow_mut(|timers| timers.wait(id));
        self.stop_timer(id);
    }

    /// The dialogs are answered: the timers that came due meanwhile go on.
    pub(super) fn resume_timers(self) {
        for (id, ms) in TIMERS.with_borrow_mut(Timers::take_waiting) {
            match ms {
                Some(ms) => self.set_timer(id, ms),
                None => self.waker().wake_timer(id),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timer_due_during_a_dialog_goes_on_after_it() {
        let mut timers = Timers(Vec::new());
        timers.started(Timer::Caret, 530);
        timers.started(Timer::Sidebar, 16);
        timers.wait(Timer::Sidebar);
        timers.wait(Timer::Sidebar);
        assert_eq!(timers.take_waiting(), vec![(Timer::Sidebar, Some(16))]);
        assert_eq!(timers.take_waiting(), vec![]);
    }

    #[test]
    fn a_timer_stopped_or_restarted_meanwhile_does_not_wait() {
        let mut timers = Timers(Vec::new());
        timers.started(Timer::Sidebar, 16);
        timers.wait(Timer::Sidebar);
        timers.stopped(Timer::Sidebar);
        assert_eq!(timers.take_waiting(), vec![]);
        timers.started(Timer::Hover, 500);
        timers.wait(Timer::Hover);
        timers.started(Timer::Hover, 200);
        assert_eq!(timers.take_waiting(), vec![]);
    }

    #[test]
    fn work_asked_for_once_from_a_thread_is_kept_once() {
        let mut timers = Timers(Vec::new());
        timers.wait(Timer::Status);
        timers.wait(Timer::Status);
        assert_eq!(timers.take_waiting(), vec![(Timer::Status, None)]);
        assert_eq!(timers.take_waiting(), vec![]);
    }
}
