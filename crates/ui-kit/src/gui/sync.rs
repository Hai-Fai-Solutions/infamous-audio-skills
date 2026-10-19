//! One timer per window keeps every widget in step with its binding and meter source.
//!
//! A window gets exactly one Vizia timer: [`start_sync`] is idempotent and installs the sync timer
//! together with the [`Ticker`] scheduler. Vizia's `Context::modify_timer` (Vizia 0.4.0) busy-loops
//! when a second timer is started while another one runs, so a second `add_timer`/`start_timer`
//! anywhere — in the app or in another library — hangs the window at 100 % CPU. Consumers that need
//! periodic or delayed work on the GUI thread must therefore schedule through [`Ticker`]
//! ([`Ticker::every`], [`Ticker::after`], [`Ticker::cancel`]) instead of starting their own timer.
//!
//! The scheduler counts sync ticks, not wall-clock time: scheduled tasks run within ±
//! [`SYNC_INTERVAL`] of the requested offset, which is fine for UI housekeeping (autosave, level
//! polling, animation) and never for audio or anything needing wall-clock precision.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use vizia_core::prelude::*;

/// How often widgets re-read their bindings (about 30 Hz).
pub const SYNC_INTERVAL: Duration = Duration::from_millis(33);
/// How long the wheel must be idle before a scroll gesture ends.
pub const SCROLL_IDLE: Duration = Duration::from_millis(400);

/// Broadcast to every widget of a window on each sync interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncTick;

impl SyncTick {
    /// The event every sync tick delivers: root-targeted, propagated to the whole subtree.
    /// The timer and the test harness both build their tick through this, so they cannot diverge.
    pub(crate) fn event() -> Event {
        Event::new(Self)
            .target(Entity::root())
            .propagate(Propagation::Subtree)
    }
}

/// Identifies one scheduled task; ids come back from [`Ticker::every`] and [`Ticker::after`].
pub type TaskId = u64;

/// The tick scheduler installed by [`start_sync`].
///
/// The model lives on the window root and runs its task list on every [`SyncTick`], so no consumer
/// needs a second Vizia timer (see the module docs: a second timer hangs the window). Register work
/// with [`Ticker::every`] or [`Ticker::after`] and stop it with [`Ticker::cancel`].
pub struct Ticker;

impl Ticker {
    /// Calls `task` roughly every `interval`, rounded up to whole sync ticks (minimum one tick).
    ///
    /// Requires the scheduler installed by [`start_sync`]; without it the task is never run and the
    /// returned id refers to nothing. Accuracy is ±[`SYNC_INTERVAL`]: the scheduler counts ticks, not
    /// wall-clock time.
    pub fn every(
        cx: &mut EventContext,
        interval: Duration,
        task: impl FnMut(&mut EventContext) + 'static,
    ) -> TaskId {
        let ticks = ticks_for(interval).max(1);
        schedule(cx, ticks, ticks, task)
    }

    /// Calls `task` once, after `delay`, rounded to whole sync ticks.
    ///
    /// Same rounding and the same precondition as [`Ticker::every`]: the scheduler must be installed.
    pub fn after(
        cx: &mut EventContext,
        delay: Duration,
        task: impl FnOnce(&mut EventContext) + 'static,
    ) -> TaskId {
        let mut pending = Some(task);
        schedule(cx, ticks_for(delay), 0, move |cx| {
            if let Some(task) = pending.take() {
                task(cx);
            }
        })
    }

    /// Removes the task `id` from the schedule, even from inside the task's own callback.
    pub fn cancel(cx: &mut EventContext, id: TaskId) {
        if let Some(marker) = cx.try_data::<SyncMarker>() {
            let tasks = Rc::clone(&marker.tasks);
            tasks.borrow_mut().tasks.retain(|task| task.id != id);
        }
    }
}

impl Model for Ticker {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| {
            if let Some(marker) = cx.try_data::<SyncMarker>() {
                // Copy the shared handle so the context borrow ends before any task runs: a task
                // may call every/after/cancel through this very context.
                let tasks = Rc::clone(&marker.tasks);
                let due: Vec<TaskFn> = {
                    let mut schedule = tasks.borrow_mut();
                    for task in schedule.tasks.iter_mut() {
                        if task.remaining > 0 {
                            task.remaining -= 1;
                        }
                        task.due = task.remaining == 0;
                        if task.due && task.interval_ticks > 0 {
                            // Recurring: re-arm and stay in the list, so a cancel from inside
                            // the callback still finds (and removes) the task.
                            task.remaining = task.interval_ticks;
                        }
                    }
                    let mut due: Vec<TaskFn> = Vec::new();
                    for task in schedule.tasks.iter() {
                        if task.due {
                            due.push(Rc::clone(&task.run));
                        }
                    }
                    // One-shots (interval_ticks 0) leave the list after running; recurring tasks
                    // stay, already re-armed.
                    schedule
                        .tasks
                        .retain(|task| !task.due || task.interval_ticks > 0);
                    due
                };
                for run in due.iter() {
                    let mut closure = run.borrow_mut();
                    (closure)(cx);
                }
            }
        });
    }
}

/// The marker and state model [`start_sync`] puts on the window root: its presence marks the one
/// sync timer this window already has, and it holds the [`Ticker`]'s task list.
struct SyncMarker {
    tasks: Rc<RefCell<Schedule>>,
}

impl Model for SyncMarker {}

/// The [`Ticker`]'s task list and id counter, shared with the handler through an `Rc`.
struct Schedule {
    tasks: Vec<Task>,
    next_id: TaskId,
}

/// A scheduled closure, boxed so a recurring task can keep its handle in the list while the
/// handler runs a copy of it.
type TaskFn = Rc<RefCell<Box<dyn FnMut(&mut EventContext) + 'static>>>;

/// One scheduled task: `run` fires when `remaining` reaches zero; `interval_ticks` of zero makes it
/// a one-shot (`Ticker::after`), anything else re-arms it (`Ticker::every`).
struct Task {
    id: TaskId,
    interval_ticks: u64,
    remaining: u64,
    due: bool,
    run: TaskFn,
}

/// Whole sync ticks `interval` rounds up to; zero for an empty duration.
fn ticks_for(interval: Duration) -> u64 {
    let tick = SYNC_INTERVAL.as_millis();
    let wanted = interval.as_millis();
    wanted.div_ceil(tick).try_into().unwrap_or(u64::MAX)
}

/// Adds a task to the installed scheduler and returns its id, or 0 (referring to nothing) when no
/// scheduler is installed.
fn schedule(
    cx: &mut EventContext,
    remaining: u64,
    interval_ticks: u64,
    task: impl FnMut(&mut EventContext) + 'static,
) -> TaskId {
    if let Some(marker) = cx.try_data::<SyncMarker>() {
        let tasks = Rc::clone(&marker.tasks);
        let mut schedule = tasks.borrow_mut();
        let id = schedule.next_id;
        schedule.next_id += 1;
        schedule.tasks.push(Task {
            id,
            interval_ticks,
            remaining,
            due: false,
            run: Rc::new(RefCell::new(Box::new(task))),
        });
        return id;
    }
    0
}

/// Starts the sync timer for the window being built. Call once, from the build closure.
///
/// Idempotent: a second call in the same window is a no-op. Vizia 0.4.0's `Context::modify_timer`
/// busy-loops when a second timer is started while another one runs, so installing a second sync
/// timer would hang the window at 100 % CPU; the [`Ticker`] is how the rest of the kit schedules
/// its periodic work on the single timer.
pub fn start_sync(cx: &mut Context) {
    if cx.try_data::<SyncMarker>().is_some() {
        return;
    }
    cx.with_current(Entity::root(), |cx| {
        SyncMarker {
            tasks: Rc::new(RefCell::new(Schedule {
                tasks: Vec::new(),
                next_id: 1,
            })),
        }
        .build(cx);
        Ticker.build(cx);
    });
    let timer = cx.add_timer(SYNC_INTERVAL, None, |cx, action| {
        if let TimerAction::Tick(_) = action {
            cx.emit_custom(SyncTick::event());
        }
    });
    cx.start_timer(timer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::testing::Harness;

    use std::cell::RefCell;
    use std::rc::Rc;

    use vizia_core::events::Timer;

    #[test]
    fn calling_start_sync_twice_installs_one_timer() {
        let mut single = Harness::new();
        start_sync(single.cx());
        let mut double = Harness::new();
        start_sync(double.cx());
        start_sync(double.cx());
        for id in 0..4 {
            assert_eq!(
                double.cx().timer_is_running(Timer(id)),
                single.cx().timer_is_running(Timer(id)),
                "a second start_sync must not install a second timer: two running timers make Context::modify_timer busy-loop (V3)"
            );
        }
    }

    #[test]
    fn every_runs_once_per_interval_in_ticks() {
        let mut harness = Harness::new();
        start_sync(harness.cx());
        let calls = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&calls);
        {
            let mut cx = EventContext::new(harness.cx());
            Ticker::every(&mut cx, Duration::from_millis(99), move |_| {
                *counted.borrow_mut() += 1;
            });
        }
        for _ in 0..9 {
            harness.sync();
        }
        assert_eq!(
            *calls.borrow(),
            3,
            "a three-tick interval must run exactly three times in nine ticks"
        );
    }

    #[test]
    fn after_runs_exactly_once() {
        let mut harness = Harness::new();
        start_sync(harness.cx());
        let calls = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&calls);
        {
            let mut cx = EventContext::new(harness.cx());
            Ticker::after(&mut cx, Duration::from_millis(66), move |_| {
                *counted.borrow_mut() += 1;
            });
        }
        for _ in 0..10 {
            harness.sync();
        }
        assert_eq!(*calls.borrow(), 1, "after must run its task exactly once");
    }

    #[test]
    fn cancel_stops_a_task_even_from_inside_itself() {
        let mut harness = Harness::new();
        start_sync(harness.cx());
        let calls = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&calls);
        let own = Rc::new(RefCell::new(0));
        let own_id = Rc::clone(&own);
        {
            let mut cx = EventContext::new(harness.cx());
            let id = Ticker::every(&mut cx, SYNC_INTERVAL, move |cx| {
                *counted.borrow_mut() += 1;
                let self_id = *own_id.borrow();
                if self_id != 0 {
                    Ticker::cancel(cx, self_id);
                }
            });
            *own.borrow_mut() = id;
        }
        for _ in 0..5 {
            harness.sync();
        }
        assert_eq!(
            *calls.borrow(),
            1,
            "the task cancels itself on its first run"
        );
    }

    #[test]
    fn an_interval_shorter_than_a_tick_runs_every_tick() {
        let mut harness = Harness::new();
        start_sync(harness.cx());
        let calls = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&calls);
        {
            let mut cx = EventContext::new(harness.cx());
            Ticker::every(&mut cx, Duration::from_millis(1), move |_| {
                *counted.borrow_mut() += 1;
            });
        }
        for _ in 0..9 {
            harness.sync();
        }
        assert_eq!(
            *calls.borrow(),
            9,
            "an interval below one sync tick runs on every tick"
        );
    }

    #[test]
    fn a_task_may_schedule_another_task() {
        let mut harness = Harness::new();
        start_sync(harness.cx());
        let inner = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&inner);
        {
            let mut cx = EventContext::new(harness.cx());
            Ticker::every(&mut cx, Duration::from_millis(99), move |cx| {
                let counted = Rc::clone(&counted);
                Ticker::after(cx, SYNC_INTERVAL, move |_| {
                    *counted.borrow_mut() += 1;
                });
            });
        }
        for _ in 0..7 {
            harness.sync();
        }
        assert_eq!(
            *inner.borrow(),
            2,
            "the outer task runs on ticks 3 and 6 and schedules a one-shot task that then runs on ticks 4 and 7"
        );
    }
}
