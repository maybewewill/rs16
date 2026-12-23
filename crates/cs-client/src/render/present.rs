//! Hands a finished frame to the GPU and the screen beside the thread that draws.
//!
//! The graphics driver takes about as long to accept and show a frame as the game takes to work
//! out the next one. Where a frame waits for nothing else (no limiter, no vertical sync, a GPU that
//! keeps up) the two run at the same time. A frame still leaves as soon as it is drawn, and there
//! is never more than one on its way: the next one writes to the queue after
//! [`Presenter::settle_queue`] and takes the surface after [`Presenter::settle`].

use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

/// What gives the frame to the GPU, then what shows it.
type Job = [Box<dyn FnOnce() + Send>; 2];

/// A frame that would wait longer than this for the last one to go out starts after it instead, so
/// that what it shows is not older for it. The GPU sets the pace then.
const GPU_KEEPS_UP: Duration = Duration::from_micros(150);

/// With more time than this before the next frame there is nothing to win, and a thread that slept
/// starts late.
const SOON: Duration = Duration::from_micros(500);

/// Showing a frame may send the window a message and wait for the answer (see
/// `vkCreateWin32SurfaceKHR`), which the thread of the window can only give between two frames.
const WINDOW_MAY_BE_ASKED: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq)]
pub(super) struct WindowMayBeAsked;

/// What the last frames took.
#[derive(Default)]
pub(super) struct Timing {
    /// When the last frame was given away.
    pub(super) given: Option<Instant>,
    /// The part of this frame that waited for the queue.
    pub(super) queue_wait: Duration,
    /// How long this frame waited for a picture of the surface.
    pub(super) surface_wait: Duration,
    /// From giving the last frame away to asking for a picture for this one, without waits.
    pub(super) work: Duration,
    /// How long the last frame took to go to the GPU and the screen.
    pub(super) way_out: Duration,
}

impl Timing {
    pub(super) fn asks_for_picture(&mut self, now: Instant) {
        let since = self.given.map(|given| now.saturating_duration_since(given));
        self.work = since.unwrap_or_default().saturating_sub(self.queue_wait);
    }

    fn gpu_keeps_up(&self) -> bool {
        self.surface_wait <= GPU_KEEPS_UP && self.way_out <= self.work + GPU_KEEPS_UP
    }
}

pub(super) struct Presenter {
    jobs: Option<SyncSender<Job>>,
    /// How long each step took.
    done: Receiver<Duration>,
    way_out: Duration,
    /// Steps of the last job still to be waited for.
    left: usize,
}

impl Presenter {
    /// `None` when the system gives no thread.
    pub(super) fn new() -> Option<Self> {
        let (jobs, todo) = sync_channel::<Job>(1);
        let (tell, done) = sync_channel(2);
        std::thread::Builder::new()
            .name("present".into())
            .spawn(move || {
                for job in todo {
                    for step in job {
                        let start = Instant::now();
                        step();
                        if tell.send(start.elapsed()).is_err() {
                            return;
                        }
                    }
                }
            })
            .ok()?;
        Some(Self {
            jobs: Some(jobs),
            done,
            way_out: Duration::ZERO,
            left: 0,
        })
    }

    /// Starts the job once the last one is done.
    pub(super) fn run(
        &mut self,
        submit: impl FnOnce() + Send + 'static,
        show: impl FnOnce() + Send + 'static,
    ) {
        self.settle();
        let job: Job = [Box::new(submit), Box::new(show)];
        self.left = job.len();
        self.way_out = Duration::ZERO;
        let sent = self.jobs.as_ref().map(|jobs| jobs.send(job));
        assert!(matches!(sent, Some(Ok(()))), "the present thread is gone");
    }

    /// Waits until the GPU has the last frame.
    pub(super) fn settle_queue(&mut self) {
        self.wait_until_left(1);
    }

    /// Waits until the last frame is shown. How long its steps took, `None` when it was not here.
    pub(super) fn settle(&mut self) -> Option<Duration> {
        let waits = !self.is_settled();
        self.wait_until_left(0);
        waits.then_some(self.way_out)
    }

    /// Like [`Self::settle`], but gives up when the window may have to answer messages first.
    pub(super) fn try_settle(&mut self) -> Result<Option<Duration>, WindowMayBeAsked> {
        let waits = !self.is_settled();
        while self.left > 0 {
            match self.done.recv_timeout(WINDOW_MAY_BE_ASKED) {
                Ok(took) => self.step_done(took),
                Err(RecvTimeoutError::Timeout) => return Err(WindowMayBeAsked),
                Err(RecvTimeoutError::Disconnected) => panic!("the present thread is gone"),
            }
        }
        Ok(waits.then_some(self.way_out))
    }

    fn wait_until_left(&mut self, steps: usize) {
        while self.left > steps {
            let took = self.done.recv().ok();
            self.step_done(took.expect("the present thread is gone"));
        }
    }

    pub(super) fn is_settled(&self) -> bool {
        self.left == 0
    }

    fn step_done(&mut self, took: Duration) {
        self.way_out += took;
        self.left -= 1;
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.jobs = None;
        while self.left > 0 && self.done.recv().is_ok() {
            self.left -= 1;
        }
    }
}

/// Whether the next frame may be worked out while this one goes to the screen. `until_next`: how
/// long the limiter still holds it back.
pub(super) fn may_overlap(
    until_next: Option<Duration>,
    mode: wgpu::PresentMode,
    timing: &Timing,
) -> bool {
    until_next.is_some_and(|t| t <= SOON)
        && mode == wgpu::PresentMode::Immediate
        && timing.gpu_keeps_up()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, mpsc};

    use super::*;

    #[test]
    fn one_job_at_a_time_in_order_and_settle_waits_for_it() {
        let mut p = Presenter::new().expect("a thread");
        p.settle();
        let count = Arc::new(AtomicU32::new(0));
        for n in 0..100 {
            let (submitted, shown) = (count.clone(), count.clone());
            p.run(
                move || assert_eq!(submitted.fetch_add(1, Ordering::SeqCst), 2 * n),
                move || assert_eq!(shown.fetch_add(1, Ordering::SeqCst), 2 * n + 1),
            );
            if n % 3 == 0 {
                p.settle();
                assert_eq!(count.load(Ordering::SeqCst), 2 * n + 2);
            }
        }
        p.settle();
        assert_eq!(count.load(Ordering::SeqCst), 200);
    }

    #[test]
    fn the_queue_is_free_before_the_frame_is_shown_and_dropping_waits() {
        let mut p = Presenter::new().expect("a thread");
        let (go, wait) = mpsc::channel::<()>();
        let done = Arc::new(AtomicU32::new(0));
        let (submitted, shown) = (done.clone(), done.clone());
        p.run(
            move || submitted.store(1, Ordering::SeqCst),
            move || {
                let _ = wait.recv();
                shown.store(2, Ordering::SeqCst);
            },
        );
        p.settle_queue();
        assert_eq!(done.load(Ordering::SeqCst), 1);
        assert_eq!(p.try_settle(), Err(WindowMayBeAsked));
        go.send(()).expect("the job waits");
        drop(p);
        assert_eq!(done.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_frame_that_waits_for_something_goes_out_first() {
        use wgpu::PresentMode::{Fifo, Immediate};
        let us = Duration::from_micros;
        let quick = Timing {
            surface_wait: us(20),
            work: us(300),
            way_out: us(340),
            ..Timing::default()
        };
        let (now, later) = (Some(Duration::ZERO), Some(us(8000)));
        assert!(may_overlap(now, Immediate, &quick));
        assert!(!may_overlap(None, Immediate, &quick), "nobody asked for it");
        assert!(!may_overlap(later, Immediate, &quick), "the limiter waits");
        assert!(!may_overlap(now, Fifo, &quick), "the screen sets the pace");
        let no_picture = Timing {
            surface_wait: us(1000),
            ..quick
        };
        assert!(!may_overlap(now, Immediate, &no_picture));
        let slow_way_out = Timing {
            surface_wait: us(20),
            way_out: us(1000),
            ..no_picture
        };
        assert!(!may_overlap(now, Immediate, &slow_way_out));
    }

    #[test]
    fn the_work_of_a_frame_is_timed_without_its_waits_and_the_way_out_as_a_whole() {
        let ms = Duration::from_millis;
        let start = Instant::now();
        let mut timing = Timing {
            given: Some(start),
            queue_wait: ms(2),
            ..Timing::default()
        };
        timing.asks_for_picture(start + ms(5));
        assert_eq!(timing.work, ms(3));

        let mut p = Presenter::new().expect("a thread");
        let step = move || std::thread::sleep(ms(5));
        p.run(step, step);
        assert!(p.settle().is_some_and(|took| took >= ms(10)));
        assert_eq!(p.settle(), None, "a frame counts once");
        p.run(|| (), || ());
        let took = p.try_settle().expect("nothing asks the window");
        assert!(
            took.is_some_and(|took| took < ms(10)),
            "only the last frame counts"
        );
    }
}
