//! Threads that call the graphics driver.
//!
//! When a thread ends that has used Vulkan, NVIDIA's driver waits inside of the thread's exit, where
//! Windows lets nobody load a library, for a thread of its own. That one can need a lock another
//! thread holds in the driver while it loads a library, and then the whole program stands still.
//! These threads never end: they take the next work, and the end of the program stops them.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::{io, thread};

type Work = Box<dyn FnOnce() + Send>;

/// The threads that wait for work.
static IDLE: Mutex<Vec<Sender<Work>>> = Mutex::new(Vec::new());

/// Runs `work` beside the caller. An error when the system gives no thread.
pub(crate) fn run(work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let idle = IDLE.lock().unwrap_or_else(PoisonError::into_inner).pop();
    let worker = idle.map_or_else(start, Ok)?;
    let sent = worker.send(Box::new(work));
    sent.map_err(|_| io::Error::other("the thread is gone"))
}

fn start() -> io::Result<Sender<Work>> {
    let (worker, todo) = channel::<Work>();
    let me = worker.clone();
    let name = "driver".to_owned();
    thread::Builder::new().name(name).spawn(move || {
        // It holds a sender of its own, so this never ends.
        while let Ok(work) = todo.recv() {
            // What the work owned is gone after a panic; that is how others learn of it.
            let _ = catch_unwind(AssertUnwindSafe(work));
            let mut idle = IDLE.lock().unwrap_or_else(PoisonError::into_inner);
            idle.push(me.clone());
        }
    })?;
    Ok(worker)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_thread_takes_the_next_work_also_after_a_panic() {
        let (tell, told) = channel();
        // The other tests use these threads too, so only one of many has to come back.
        let mut seen = std::collections::HashSet::new();
        for n in 0..200 {
            let tell = tell.clone();
            run(move || {
                tell.send(thread::current().id()).expect("the test waits");
                assert!(n % 7 != 0, "this one fails on purpose");
            })
            .expect("a thread");
            let id = told.recv_timeout(Duration::from_secs(20)).expect("ran");
            seen.insert(id);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(seen.len() < 100, "{} threads for 200 works", seen.len());
    }
}
