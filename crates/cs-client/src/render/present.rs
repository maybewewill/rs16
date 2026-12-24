//! Hands a finished frame to the GPU and the screen beside the thread that draws.
//!
//! The graphics driver takes about as long to accept and show a frame as the game takes to work
//! out the next one. Where a frame waits for nothing else (no limiter, no vertical sync, a GPU that
//! keeps up) the two run at the same time. A frame still leaves as soon as it is drawn, and there
//! is never more than one on its way: the next one writes to the queue after
//! [`Presenter::settle_queue`] and takes the surface after [`Presenter::settle`].

use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use super::driver_thread;

#[derive(Clone, Copy)]
enum Part {
    /// Ends the recording of a frame.
    Finish,
    /// Gives it to the GPU, or shows it.
    WayOut,
}

type Step = (Part, Box<dyn FnOnce() + Send>);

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
    /// From giving the last frame away to asking for a picture for this one, without waits and
    /// without the end of the recording.
    pub(super) work: Duration,
    /// How long the end of the recording took, wherever it was done.
    pub(super) finish: Duration,
    /// The part of that in this thread for this frame.
    pub(super) finish_here: Duration,
    /// How long the last frame took to go to the GPU and the screen.
    pub(super) way_out: Duration,
}

impl Timing {
    pub(super) fn asks_for_picture(&mut self, now: Instant) {
        let since = self.given.map(|given| now.saturating_duration_since(given));
        let not_work = self.queue_wait + self.finish_here;
        self.work = since.unwrap_or_default().saturating_sub(not_work);
    }

    fn gpu_keeps_up(&self) -> bool {
        self.surface_wait <= GPU_KEEPS_UP && self.way_out <= self.work + self.finish + GPU_KEEPS_UP
    }

    /// Whether the thread that gives the frames away has less to do than this one, so that the end
    /// of the recording is better done there.
    pub(super) fn may_finish_beside(&self) -> bool {
        self.way_out <= self.work
    }
}

pub(super) struct Presenter {
    steps: Option<SyncSender<Step>>,
    /// How long each step took.
    done: Receiver<(Part, Duration)>,
    /// How long the last [`Self::begin`] took, until somebody takes it.
    pub(super) finish: Option<Duration>,
    way_out: Duration,
    /// `way_out` is of a frame nobody has asked about yet.
    news: bool,
    /// Steps still to be waited for.
    left: usize,
    /// The last of them that belong to a frame [`Self::run`] did not get yet.
    begun: usize,
}

impl Presenter {
    /// `None` when the system gives no thread.
    pub(super) fn new() -> Option<Self> {
        let (steps, todo) = sync_channel::<Step>(3);
        let (tell, done) = sync_channel(3);
        let work = move || {
            for (part, step) in todo {
                let start = Instant::now();
                step();
                if tell.send((part, start.elapsed())).is_err() {
                    return;
                }
            }
        };
        driver_thread::run(work).ok()?;
        Some(Self {
            steps: Some(steps),
            done,
            finish: None,
            way_out: Duration::ZERO,
            news: false,
            left: 0,
            begun: 0,
        })
    }

    /// Starts the first step of the next frame if the last one is out, else gives it back.
    pub(super) fn begin<F: FnOnce() + Send + 'static>(&mut self, finish: F) -> Option<F> {
        while self.left > 0 {
            match self.done.try_recv() {
                Ok(took) => self.step_done(took),
                Err(_) => return Some(finish),
            }
        }
        self.send((Part::Finish, Box::new(finish)));
        self.begun = 1;
        None
    }

    /// Whether nothing but the step of [`Self::begin`] was under way; then that is over.
    pub(super) fn end_begun(&mut self) -> bool {
        let alone = self.left == self.begun;
        if alone {
            self.settle();
        }
        alone
    }

    fn send(&mut self, step: Step) {
        let sent = self.steps.as_ref().map(|steps| steps.send(step));
        assert!(matches!(sent, Some(Ok(()))), "the present thread is gone");
        self.left += 1;
    }

    /// Gives the frame away once the last one is out.
    pub(super) fn run(
        &mut self,
        submit: impl FnOnce() + Send + 'static,
        show: impl FnOnce() + Send + 'static,
    ) {
        self.wait_until_left(self.begun);
        self.begun = 0;
        self.way_out = Duration::ZERO;
        self.news = true;
        self.send((Part::WayOut, Box::new(submit)));
        self.send((Part::WayOut, Box::new(show)));
    }

    /// Waits until the GPU has the last frame.
    pub(super) fn settle_queue(&mut self) {
        self.begun = 0;
        self.wait_until_left(1);
    }

    /// Waits until the last frame is shown. How long its steps took, `None` when it was not here.
    pub(super) fn settle(&mut self) -> Option<Duration> {
        self.wait_until_left(0);
        self.begun = 0;
        self.take_way_out()
    }

    fn take_way_out(&mut self) -> Option<Duration> {
        std::mem::take(&mut self.news).then_some(self.way_out)
    }

    /// Waits like [`Self::settle`], but not for what [`Self::begin`] started, and gives up when
    /// the window may have to answer messages first.
    pub(super) fn try_settle(&mut self) -> Result<Option<Duration>, WindowMayBeAsked> {
        while self.left > self.begun {
            match self.done.recv_timeout(WINDOW_MAY_BE_ASKED) {
                Ok(took) => self.step_done(took),
                Err(RecvTimeoutError::Timeout) => return Err(WindowMayBeAsked),
                Err(RecvTimeoutError::Disconnected) => panic!("the present thread is gone"),
            }
        }
        Ok(self.take_way_out())
    }

    fn wait_until_left(&mut self, steps: usize) {
        while self.left > steps {
            let took = self.done.recv().ok();
            self.step_done(took.expect("the present thread is gone"));
        }
    }

    fn step_done(&mut self, (part, took): (Part, Duration)) {
        match part {
            Part::Finish => self.finish = Some(took),
            Part::WayOut => self.way_out += took,
        }
        self.left -= 1;
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.steps = None;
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
    fn a_begun_frame_keeps_its_order_and_is_not_waited_for_when_a_picture_is_asked_for() {
        let mut p = Presenter::new().expect("a thread");
        let (go, wait) = mpsc::channel::<()>();
        let (tell, finished) = mpsc::channel();
        let finish = move || {
            let _ = wait.recv();
            tell.send(1).expect("somebody waits");
        };
        assert!(p.begin(finish).is_none(), "the thread had nothing to do");
        assert_eq!(p.try_settle(), Ok(None), "no frame before this one");
        let sum = Arc::new(AtomicU32::new(0));
        let (submitted, shown) = (sum.clone(), sum.clone());
        let (show, held) = mpsc::channel::<()>();
        p.run(
            move || submitted.store(finished.iter().sum(), Ordering::SeqCst),
            move || {
                let _ = held.recv();
                shown.fetch_add(1, Ordering::SeqCst);
            },
        );
        go.send(()).expect("it waits");
        p.settle_queue();
        assert!(p.finish.take().is_some());
        assert_eq!(sum.load(Ordering::SeqCst), 1);
        assert!(p.begin(|| ()).is_some(), "the last frame is not out");
        assert!(!p.end_begun());
        show.send(()).expect("it waits");
        assert!(p.settle().is_some());
        assert_eq!(sum.load(Ordering::SeqCst), 2);

        // A frame that is given up.
        assert!(p.begin(|| ()).is_none());
        assert!(p.end_begun());
        assert_eq!(p.settle(), None);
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

        // The end of the recording goes where less is to do, and where the last one was done does
        // not change what is decided next.
        let start = Instant::now();
        let decide = |finish_here, way_out| {
            let mut timing = Timing {
                given: Some(start),
                finish: us(100),
                finish_here,
                way_out,
                ..quick
            };
            timing.asks_for_picture(start + us(300) + finish_here);
            let beside = timing.may_finish_beside();
            (may_overlap(now, Immediate, &timing), beside)
        };
        for here in [us(0), us(100)] {
            assert_eq!(decide(here, us(300)), (true, true));
            assert_eq!(decide(here, us(301)), (true, false));
            assert_eq!(decide(here, us(551)), (false, false));
        }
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
