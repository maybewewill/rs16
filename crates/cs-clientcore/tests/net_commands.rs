//! The commands the client makes against the commands the server runs, over a loopback that
//! holds them back (`host_limitlocal 1`) and loses packets.

mod predict_support;

use cs_clientcore::ConnState;
use cs_proto48::delta::DeltaRegistry;
use cs_proto48::messages::{ClcMessage, parse_clc_stream};
use cs_proto48::netchan::{FRAGMENT_S2C_MAX_SIZE, NetChan};
use cs_transport::PacketTransport;
use predict_support::*;

/// Walks 400 frames of 10 ms and compares what the server ran with what the client made: each
/// command once, in order, under its own number. `lose` picks the steps whose packets are lost.
fn every_command_runs_once(cmdrate: &str, lose: impl Fn(u32) -> bool) {
    let (map, world) = server_map(map_entities(None));
    let mut l = Loop::new(map, world);
    l.conn.set_cvar("host_limitlocal", "1");
    l.conn.set_cvar("cl_cmdrate", cmdrate);
    for _ in 0..20 {
        l.step(Some(idle(10)));
    }
    l.server.game_mut().commands_run.clear();
    let mut lost = 0;
    for i in 0..400u32 {
        let cmd = Some(walk(10, IN_FORWARD, 250.0, 0.0, 90.0));
        if lose(i) {
            lost += 1;
            l.lose_one_step(cmd);
        } else {
            l.step(cmd);
        }
    }
    let run = std::mem::take(&mut l.server.game_mut().commands_run);
    // Two packets may be under way at the end.
    assert!((394..=402).contains(&run.len()), "ran {}", run.len());
    for w in run.windows(2) {
        assert_eq!(w[1].0, w[0].0 + 1, "rate {cmdrate}, {lost} losses: {run:?}");
    }
    assert!(run.iter().all(|c| c.1 == 10));
    assert!(l.conn.predictor().prediction().predicted);
}

#[test]
fn commands_held_back_by_cl_cmdrate_are_not_taken_for_lost() {
    for rate in ["30", "60", "100"] {
        every_command_runs_once(rate, |_| false);
    }
}

#[test]
fn the_backups_cover_a_lost_packet() {
    // Two new commands and two backups per packet at `cl_cmdrate` 60: one lost packet costs
    // nothing. The steps alternate between ones that send and ones that do not.
    every_command_runs_once("60", |i| i % 11 == 5);
}

/// Whether the packets the client sends in one frame without the server ask for a delta update.
fn frame_without_the_server(l: &mut Loop, chan: &mut NetChan, dt: f64) -> bool {
    l.now += dt;
    l.conn.queue_cmd(idle(10));
    l.conn.pump(l.now);
    let schema = DeltaRegistry::cs16_default()
        .get("usercmd_t")
        .unwrap()
        .clone();
    let mut delta = None;
    while let Some((_, raw)) = l.hub.recv() {
        let Ok(Some(packet)) = chan.process_packet(&raw) else {
            continue;
        };
        for m in parse_clc_stream(&packet.payload, &schema, packet.sequence).unwrap() {
            match m {
                ClcMessage::Move { .. } => delta = delta.or(Some(false)),
                ClcMessage::Delta(_) => delta = Some(true),
                _ => {}
            }
        }
    }
    delta.expect("a packet with a clc_move in every frame")
}

#[test]
fn a_silent_server_is_a_connection_problem_after_15_s_and_left_after_cl_timeout() {
    let (map, world) = server_map(map_entities(None));
    let mut l = Loop::new(map, world);
    let mut chan = NetChan::new(FRAGMENT_S2C_MAX_SIZE);
    // The answer to the last frame is still waiting; from then on there is silence.
    frame_without_the_server(&mut l, &mut chan, 0.01);
    let silent_since = l.now;
    // 100 commands unanswered, but not for 15 s yet.
    for _ in 0..1490 {
        assert!(frame_without_the_server(&mut l, &mut chan, 0.01));
        assert!(!l.conn.connection_problem());
    }
    for _ in 0..20 {
        frame_without_the_server(&mut l, &mut chan, 0.01);
    }
    // hw.dll `0x101a3a40`: the warning, and no update to ask a delta from.
    assert!(l.conn.connection_problem());
    assert!(!frame_without_the_server(&mut l, &mut chan, 0.01));

    // The server is back: the next update is a full one and the warning runs out.
    let full = l.conn.stats().full_updates;
    for _ in 0..150 {
        l.step(Some(idle(10)));
    }
    assert!(l.conn.stats().full_updates > full);
    assert!(!l.conn.connection_problem());
    assert!(l.conn.last_entity_seq().is_some());

    // Silent again, for `cl_timeout` seconds (hw.dll `0x101a4d50`).
    assert!(l.now - silent_since > 16.0);
    l.conn.set_cvar("cl_timeout", "20");
    frame_without_the_server(&mut l, &mut chan, 0.01);
    for _ in 0..199 {
        frame_without_the_server(&mut l, &mut chan, 0.1);
    }
    assert_eq!(l.conn.state(), &ConnState::InGame);
    for _ in 0..3 {
        l.now += 0.1;
        l.conn.pump(l.now);
    }
    assert_eq!(
        l.conn.state(),
        &ConnState::Disconnected("Connection to server timed out.".to_string())
    );
}

/// Walks on while the server is silent: the view goes on for the commands `CL_PredictMovement`
/// allows, then stands, and the warning does not throw it back to the last frame's origin.
#[test]
fn prediction_stops_after_61_unanswered_commands_and_stays_there() {
    let (map, world) = server_map(map_entities(None));
    let mut l = Loop::new(map, world);
    let mut chan = NetChan::new(FRAGMENT_S2C_MAX_SIZE);
    let cmd = || walk(10, IN_FORWARD, 250.0, 0.0, 90.0);
    for _ in 0..42 {
        l.step(Some(cmd()));
    }
    // The server answers not every command. An answer is read a step after it was sent, so one
    // step before the next answer is due to be read, the server has answered the last command.
    let mut to_next_answer = || {
        let read = |l: &Loop| l.conn.stats().full_updates + l.conn.stats().delta_updates;
        let before = read(&l);
        (1..20)
            .find(|_| {
                l.step(Some(cmd()));
                read(&l) > before
            })
            .expect("an answer")
    };
    to_next_answer();
    let spacing = to_next_answer();
    for _ in 1..spacing {
        l.step(Some(cmd()));
    }
    // From here on the server does not run; its last answer is read in the first frame.
    l.now += 0.01;
    l.conn.queue_cmd(cmd());
    l.conn.pump(l.now);
    let origin = |l: &Loop| l.conn.predictor().prediction().simorg;
    let start = origin(&l);
    let (mut last, mut frames_moved, mut stopped) = (start, 1, false);
    for _ in 0..200 {
        l.now += 0.01;
        l.conn.queue_cmd(cmd());
        l.conn.pump(l.now);
        if origin(&l) == last {
            stopped = true;
        } else {
            assert!(!stopped, "the view stands once it has stopped");
            frames_moved += 1;
        }
        last = origin(&l);
    }
    // hw.dll `0x101ab760`: outgoing - acknowledged + 1 < 63 before the number goes up.
    assert_eq!(frames_moved, 61);
    assert!((last - start).length() > 100.0);
    assert_eq!(l.conn.notify_lines().count(), 0);

    for _ in 0..160 {
        frame_without_the_server(&mut l, &mut chan, 0.1);
    }
    let lines: Vec<_> = l.conn.notify_lines().collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].0, 0);
    assert_eq!(lines[0].1.text, "WARNING:  Connection Problem");
    assert_eq!(lines[0].1.color, [1.0, 0.2, 0.0]);
    assert_eq!(origin(&l), last);
    assert!(l.conn.predictor().prediction().predicted);
}

#[test]
fn cl_showerror_prints_errors_over_half_a_unit() {
    // Twice: `CL_RedoPrediction` (hw.dll `0x101ac270`) checks the frame as it is read, and
    // `CL_PredictMovement` once more before the correction has reached the prediction.
    for (on, printed) in [("0", 0), ("1", 2)] {
        let (map, world) = server_map(map_entities(None));
        let mut l = Loop::new(map, world);
        l.conn.set_cvar("cl_showerror", on);
        for _ in 0..20 {
            l.step(Some(idle(10)));
        }
        assert_eq!(l.conn.notify_lines().count(), 0);
        // Moved by the server alone, so the client cannot have predicted it.
        l.server.game_mut().actions.push(Box::new(|_, eng| {
            eng.ent_mut(eng.client_edict(0)).unwrap().origin.x += 8.0;
        }));
        for _ in 0..4 {
            l.step(Some(idle(10)));
        }
        let lines: Vec<_> = l.conn.notify_lines().collect();
        assert_eq!(lines.len(), printed);
        if let Some((slot, line)) = lines.first() {
            assert_eq!(*slot, 11);
            assert!(line.text.starts_with("pred. error "), "{}", line.text);
            assert!(line.text.ends_with(" units"), "{}", line.text);
            assert_eq!(line.color, [1.0; 3]);
        }
        // `Con_NPrintf`: 4 s.
        for _ in 0..401 {
            l.step(Some(idle(10)));
        }
        assert_eq!(l.conn.notify_lines().count(), 0);
    }
}

#[test]
fn a_long_frame_does_not_time_out_when_the_answer_is_waiting() {
    let (map, world) = server_map(map_entities(None));
    let mut l = Loop::new(map, world);
    l.conn.set_cvar("cl_updaterate", "100");
    for _ in 0..10 {
        l.step(Some(idle(10)));
    }
    l.now += 100.0;
    l.conn.pump(l.now);
    assert_eq!(l.conn.state(), &ConnState::InGame);
}

#[test]
fn cl_updaterate_and_ex_interp_are_corrected_with_a_message() {
    let (map, world) = server_map(map_entities(None));
    let mut l = Loop::new(map, world);
    l.conn.take_cvar_resets();
    // (cvar, value, kept value, message) in the order they are typed.
    let cases = [
        (
            "cl_updaterate",
            "5",
            "20",
            "cl_updaterate minimum is 10.000000, resetting to default (20)",
        ),
        (
            "cl_updaterate",
            "200",
            "102",
            "cl_updaterate maximum is 102.000000, resetting to maximum (102)",
        ),
        (
            "ex_interp",
            "0",
            "0.009000",
            "ex_interp forced up to 9 msec",
        ),
        (
            "ex_interp",
            "0.5",
            "0.100000",
            "ex_interp forced down to 100 msec",
        ),
    ];
    for (name, value, kept, line) in cases {
        l.conn.take_console_lines();
        l.conn.set_cvar(name, value);
        l.step(Some(idle(10)));
        l.step(Some(idle(10)));
        assert_eq!(
            l.conn.cvars().find(name).unwrap().value,
            kept,
            "{name} {value}"
        );
        let lines = l.conn.take_console_lines();
        assert_eq!(lines.iter().filter(|l| *l == line).count(), 1, "{lines:?}");
        assert_eq!(l.conn.take_cvar_resets(), vec![(name, kept.to_string())]);
    }
    // A millisecond more or less than the limit stands: 101 ms.
    l.conn.set_cvar("ex_interp", "0.1019");
    l.step(Some(idle(10)));
    assert_eq!(l.conn.cvars().find("ex_interp").unwrap().value, "0.1019");

    // A shell that sets the refused value again in every frame is told once.
    l.conn.take_console_lines();
    for _ in 0..5 {
        l.conn.set_cvar("ex_interp", "0.5");
        l.step(Some(idle(10)));
    }
    assert_eq!(l.conn.take_console_lines().len(), 1);
}
