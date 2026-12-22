//! The frame pacer against the real clock. Not in CI: it needs an idle machine.
//! `cargo test -p cs-client --test frame_pacer_timing -- --ignored --nocapture`

#![cfg(not(target_arch = "wasm32"))]

use std::time::{Duration, Instant};

use cs_client::input::{CmdClock, FramePacer, Pace};

#[test]
#[ignore = "measures the real clock for 10 seconds; run it by hand on an idle machine"]
fn a_thousand_real_frames_run_at_retail_pace() {
    const FRAMES: usize = 1000;
    let target = FramePacer::target(100.0, 1.0);
    let mut last = Instant::now();
    let mut pacer = FramePacer::new(last);
    let mut clock = CmdClock::default();
    let mut frames = Vec::with_capacity(FRAMES);
    let mut nines = 0;
    while frames.len() < FRAMES {
        let now = Instant::now();
        match pacer.poll(now, target) {
            Pace::Run => {
                let dt = now - last;
                last = now;
                nines += u32::from(clock.msec(dt.as_secs_f64()) == 9);
                frames.push(dt);
            }
            Pace::Poll => std::hint::spin_loop(),
            Pace::SleepUntil(t) => std::thread::sleep(t.saturating_duration_since(now)),
        }
    }
    let total: Duration = frames.iter().sum();
    let fps = FRAMES as f64 / total.as_secs_f64();
    frames.sort();
    let ms = |i: usize| frames[i].as_secs_f64() * 1000.0;
    println!(
        "min {:.4} ms, median {:.4} ms, 95% {:.4} ms, 99% {:.4} ms, max {:.4} ms, {fps:.2} fps, {nines} x 9 ms",
        ms(0),
        ms(FRAMES / 2),
        ms(FRAMES * 95 / 100),
        ms(FRAMES * 99 / 100),
        ms(FRAMES - 1)
    );
    assert!(ms(0) >= 9.950, "a frame ran early");
    assert!((ms(FRAMES / 2) - 9.95).abs() <= 0.02);
    assert!((100.3..=100.5).contains(&fps), "{fps}");
}
