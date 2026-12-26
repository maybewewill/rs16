//! The last seconds of the game: everybody goes back in time together, or one client sees them
//! again through other eyes. The game here is a ball that flies along x, one unit in a hundredth
//! of a second, a counter, and players that stand where the test puts them.

use std::collections::BTreeMap;

use cs_cvar::CVarRegistry;
use cs_engine::consts::{EF_NODRAW, MOVETYPE_NONE, SOLID_NOT, SOLID_TRIGGER};
use cs_engine::{
    ClientState, EdictId, EngineApi, Eye, GameDll, MsgDest, Server, ServerConfig, ServerMap,
};
use cs_probe::{ProbeClient, ProbeConfig, ProbeState};
use cs_proto48::crypto::md5_hex;
use cs_proto48::delta::{DeltaRegistry, GoldSrcClientData, GoldSrcEntityState, GoldSrcUserCmd};
use cs_proto48::messages::SvcMessage;
use cs_proto48::usermsg::UserMsgRegistry;
use cs_transport::{LoopbackEndpoint, LoopbackHub, PeerAddr};
use glam::Vec3;

type Probe = ProbeClient<LoopbackEndpoint>;
type Private = dyn std::any::Any + Send;

const FRAME: f64 = 0.01;
/// Units and degrees per second.
const WALK: f32 = 250.0;
const TURN: f32 = 90.0;

#[derive(Default)]
struct Ball {
    counter: u32,
    ball: Option<EdictId>,
    /// `(seconds, kept)` of every `restore_state`.
    restored: Vec<(f64, u32)>,
    shown: Vec<f64>,
    views: Vec<(u8, Option<u16>)>,
    commands_run: usize,
    explode: bool,
    /// The players walk along x and turn, with their commands, instead of being put somewhere.
    walk: bool,
}

impl GameDll for Ball {
    fn usermsgs(&self) -> UserMsgRegistry {
        UserMsgRegistry::default()
    }
    fn server_activate(&mut self, eng: &mut EngineApi<'_>) {
        eng.precache_model("models/ball.mdl").unwrap();
        eng.precache_sound("ball.wav").unwrap();
        eng.precache_event("events/ball.sc");
        let ball = eng.create_entity("ball").unwrap();
        eng.set_model(ball, "models/ball.mdl");
        eng.set_private(ball, 0_u32);
        self.ball = Some(ball);
    }
    fn server_deactivate(&mut self, _: &mut EngineApi<'_>) {}
    fn spawn_entity(
        &mut self,
        _: &mut EngineApi<'_>,
        _: EdictId,
        _: &str,
        _: &[(String, String)],
    ) -> bool {
        true
    }
    fn client_connect(&mut self, _: &mut EngineApi<'_>, _: u8) -> Result<(), String> {
        Ok(())
    }
    fn client_put_in_server(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        let id = eng.client_edict(slot);
        eng.set_model(id, "models/ball.mdl");
        let v = eng.ent_mut(id).unwrap();
        v.health = 100.0;
        v.view_ofs = Vec3::new(0.0, 0.0, 17.0);
        eng.set_origin(id, Vec3::new(0.0, 100.0 * f32::from(slot), 0.0));
    }
    fn client_disconnect(&mut self, _: &mut EngineApi<'_>, _: u8) {}
    fn client_command(&mut self, _: &mut EngineApi<'_>, _: u8, _: &[String]) {}
    fn client_userinfo_changed(&mut self, _: &mut EngineApi<'_>, _: u8) {}
    fn run_usercmd(&mut self, eng: &mut EngineApi<'_>, slot: u8, cmd: &GoldSrcUserCmd, _: u32) {
        self.commands_run += 1;
        if self.walk {
            let seconds = f32::from(cmd.msec) / 1000.0;
            let (id, now) = (eng.client_edict(slot), eng.time() as f32);
            let v = eng.ent_mut(id).unwrap();
            v.animtime = now;
            v.angles.y += TURN * seconds;
            v.v_angle.y = v.angles.y;
            let origin = v.origin + Vec3::X * WALK * seconds;
            eng.set_origin(id, origin);
        }
    }
    fn start_frame(&mut self, eng: &mut EngineApi<'_>, _: f32) {
        self.counter += 1;
        let ball = self.ball.unwrap();
        *eng.private_mut::<u32>(ball).unwrap() += 1;
        let x = (eng.time() * 100.0) as f32;
        eng.set_origin(ball, Vec3::new(x, 0.0, 0.0));
        for slot in 0..eng.max_clients() {
            let id = eng.client_edict(slot);
            if self.walk {
                // A bot has a command in every fourth frame.
                if eng.is_fake_client(slot) && self.counter.is_multiple_of(4) {
                    eng.run_player_move(slot, Vec3::ZERO, 0.0, 0.0, 0.0, 0, 0, 40);
                }
            } else if eng.ent(id).is_some_and(|v| v.modelindex != 0) {
                eng.set_origin(id, Vec3::new(x, 100.0 * f32::from(slot), 0.0));
            }
        }
        if std::mem::take(&mut self.explode) {
            eng.emit_sound(ball, 1, "ball.wav", 1.0, 1.0, 100);
            eng.temp_entity(MsgDest::Broadcast, 3, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        }
    }
    fn update_client_data(&mut self, eng: &mut EngineApi<'_>, slot: u8) -> GoldSrcClientData {
        let v = eng.ent(eng.client_edict(slot)).unwrap();
        GoldSrcClientData {
            origin: v.origin,
            view_ofs: v.view_ofs,
            health: v.health,
            iuser1: v.iuser1,
            ..Default::default()
        }
    }
    fn copy_state(&self) -> Option<Box<Private>> {
        Some(Box::new((self.counter, self.ball)))
    }
    fn copy_private(&self, private: &Private) -> Option<Box<Private>> {
        Some(Box::new(*private.downcast_ref::<u32>()?))
    }
    fn restore_state(&mut self, _: &mut EngineApi<'_>, state: &Private, seconds: f64, kept: u32) {
        let state: &(u32, Option<EdictId>) = state.downcast_ref().unwrap();
        (self.counter, self.ball) = *state;
        self.restored.push((seconds, kept));
    }
    fn show_moment(&mut self, _: &mut EngineApi<'_>, time: f64) {
        self.shown.push(time);
    }
    fn watch_view(&mut self, _: &mut EngineApi<'_>, slot: u8, eye: Option<&Eye>) {
        self.views.push((slot, eye.map(|e| e.viewmodel)));
    }
}

struct Picture {
    /// The clock of the client.
    time: f64,
    /// By entity number where the original client puts it, and its angles.
    drawn: BTreeMap<u16, (Vec3, Vec3)>,
}

struct Bench {
    server: Server<Ball>,
    hub: LoopbackHub,
    now: f64,
}

impl Bench {
    fn new() -> Self {
        let cfg = ServerConfig {
            max_clients: 4,
            ..ServerConfig::default()
        };
        let map = ServerMap::stub("test");
        let deltas = DeltaRegistry::cs16_default();
        let cvars = CVarRegistry::new_with_defaults();
        Self {
            server: Server::new(cfg, map, Ball::default(), deltas, cvars),
            hub: LoopbackHub::new(),
            now: 0.0,
        }
    }

    fn join(&mut self, name: &str) -> Probe {
        let endpoint = self.hub.connect();
        let cfg = ProbeConfig {
            name: name.to_string(),
            steam_id: 76_561_197_960_265_728 + u64::from(endpoint.id()),
            cdkey_md5_hex: md5_hex(name.as_bytes()),
        };
        let mut probe = ProbeClient::new(endpoint, PeerAddr::Loopback(0), cfg);
        probe.connect();
        self.run(&mut [&mut probe], 1.5);
        assert_eq!(probe.state(), &ProbeState::InGame);
        probe
    }

    fn run(&mut self, probes: &mut [&mut Probe], seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as usize {
            self.now += FRAME;
            for probe in probes.iter_mut() {
                probe.pump(self.now);
                // Whatever the game does, the time that a client is told never goes back.
                let [new, old] = probe.core().frames().clock.mtime;
                assert!(new >= old, "{new} after {old}");
            }
            self.server.frame(&mut self.hub, self.now);
        }
    }

    /// The pictures of a client that draws 60 in a second.
    fn film(&mut self, probe: &mut Probe, seconds: f64) -> Vec<Picture> {
        let start = self.now;
        let mut film = Vec::new();
        for tick in 1..=(seconds * 300.0).round() as u32 {
            let now = start + f64::from(tick) / 300.0;
            if tick.is_multiple_of(3) {
                self.now = now;
                self.server.frame(&mut self.hub, now);
            }
            if tick.is_multiple_of(5) {
                probe.queue_cmd(GoldSrcUserCmd {
                    msec: if tick.is_multiple_of(15) { 16 } else { 17 },
                    ..GoldSrcUserCmd::default()
                });
                probe.pump(now);
                let frames = probe.core_mut().frames_mut();
                let drawn = frames.emit(&Default::default()).entities.into_iter();
                film.push(Picture {
                    time: frames.clock.time,
                    drawn: drawn.map(|e| (e.number, (e.origin, e.angles))).collect(),
                });
            }
        }
        film
    }

    fn eng<R>(&mut self, f: impl FnOnce(&mut EngineApi<'_>) -> R) -> R {
        self.server.outside_frame(|_, eng| f(eng))
    }

    fn ball(&self) -> EdictId {
        self.server.game().ball.unwrap()
    }
}

fn ball_x(probe: &Probe, number: u16) -> f32 {
    probe.entities()[&number].origin.x
}

fn views(probe: &Probe) -> Vec<u16> {
    let views = probe.messages().iter().filter_map(|m| match m {
        SvcMessage::SetView(number) => Some(*number),
        _ => None,
    });
    views.collect()
}

#[test]
fn nothing_is_kept_until_somebody_asks() {
    let mut b = Bench::new();
    let mut p = b.join("A");
    b.run(&mut [&mut p], 1.0);
    assert_eq!(b.eng(|e| (e.past_kept(), e.go_back(1.0, 1.0))), (0.0, None));
    b.eng(|e| e.keep_past(3.0));
    b.run(&mut [&mut p], 5.0);
    let kept = b.eng(|e| e.past_kept());
    assert!((2.4..=3.1).contains(&kept), "{kept}");
    b.eng(|e| e.keep_past(0.0));
    assert_eq!(b.eng(|e| e.past_kept()), 0.0);
}

#[test]
fn the_whole_game_goes_back_and_on_from_there() {
    let mut b = Bench::new();
    let mut p = b.join("A");
    b.eng(|e| e.keep_past(10.0));
    b.run(&mut [&mut p], 3.0);
    let ball = b.ball();
    // Something is born and something dies within the time that is taken back.
    let old = b.eng(|e| e.create_entity("old").unwrap());
    b.run(&mut [&mut p], 1.0);
    let young = b.eng(|e| {
        e.remove_entity(old);
        e.create_entity("young").unwrap()
    });
    b.run(&mut [&mut p], 0.8);
    let (was, count) = (b.server.sv_time(), b.server.game().counter);
    p.clear_messages();

    let seconds = b.eng(|e| e.go_back(1.4, 2.0)).unwrap();
    assert!((1.4..2.0).contains(&seconds), "{seconds}");
    assert_eq!(b.eng(|e| e.go_back(1.0, 2.0)), None);
    let commands = b.server.game().commands_run;
    let mut last = f32::MAX;
    let mut camera = 0;
    while b.eng(|e| e.going_back()).is_some() {
        b.run(&mut [&mut p], 0.05);
        if b.eng(|e| e.going_back()).is_none() {
            break;
        }
        // The client sees the ball fly back, and looks through a camera that flies with it.
        let x = ball_x(&p, ball.index);
        assert!(x <= last, "{x} after {last}");
        last = x;
        camera = *views(&p).last().unwrap();
        let eye = &p.entities()[&camera];
        // This game moves the players between their commands, too.
        assert!((eye.origin.x - x).abs() < 4.0, "{} {x}", eye.origin.x);
        assert_eq!((eye.origin.z, eye.renderamt), (17.0, 0));
        let own = &p.entities()[&1];
        assert_eq!(
            (own.effects & EF_NODRAW, own.movetype),
            (EF_NODRAW, MOVETYPE_NONE)
        );
        assert_eq!(
            b.server.game().commands_run,
            commands,
            "nobody moves meanwhile"
        );
    }
    assert!(camera > 4 && camera != ball.index, "{camera}");

    // The game is again what it was, to the number.
    let frames = (seconds / FRAME).round() as u32;
    let game = b.server.game();
    let free_slots = 0b1110;
    assert_eq!(game.restored, [(seconds, free_slots)]);
    let shown = &game.shown;
    assert!(shown.windows(2).all(|w| w[1] <= w[0]), "{shown:?}");
    let ran = b.server.game().counter - (count - frames);
    assert!(ran <= 5, "{ran} frames since");
    assert_eq!(
        b.eng(|e| *e.private::<u32>(ball).unwrap()),
        b.server.game().counter
    );
    assert!(b.eng(|e| e.ent(old).is_some() && e.ent(young).is_none()));
    let now = b.server.sv_time();
    assert!((was - seconds - now).abs() < 0.06, "{was} {seconds} {now}");

    // The client looks through its own eyes again.
    b.run(&mut [&mut p], 0.5);
    assert_eq!(views(&p).last(), Some(&1));
    assert!(!p.entities().contains_key(&camera));
    assert_eq!(p.entities()[&1].effects & EF_NODRAW, 0);
    assert!(ball_x(&p, ball.index) > last);
    // An id from the time taken back never comes to mean something else.
    b.eng(|e| e.remove_entity(old));
    b.run(&mut [&mut p], 0.6);
    let next: Vec<EdictId> = b.eng(|e| (0..3).map(|_| e.create_entity("next").unwrap()).collect());
    assert!(
        !next.contains(&young) && b.eng(|e| e.ent(young).is_none()),
        "{next:?}"
    );
}

#[test]
fn an_animation_runs_backwards_from_the_right_pose() {
    let mut b = Bench::new();
    let mut p = b.join("A");
    b.eng(|e| e.keep_past(5.0));
    let ball = b.ball();
    b.run(&mut [&mut p], 2.0);
    let began = b.server.sv_time();
    b.eng(|e| {
        let v = e.ent_mut(ball).unwrap();
        (v.animtime, v.framerate) = (began as f32, 1.0);
    });
    b.run(&mut [&mut p], 1.0);
    // The model file is not there, so only the clock can be right: as long ago as then.
    let seconds = b.eng(|e| e.go_back(1.0, 1.0)).unwrap();
    b.run(&mut [&mut p], 0.4);
    let at = b.server.sv_time() - seconds + b.eng(|e| e.going_back()).unwrap();
    let state: &GoldSrcEntityState = &p.entities()[&ball.index];
    let ago = b.server.clock() - f64::from(state.animtime);
    assert!((ago - (at - began)).abs() < 0.1, "{ago} {at} {began}");
}

/// The steps of `number` from picture to picture, along x and in its turn, as parts of what they
/// should be in the time that went by on the clock of the client.
fn steps(film: &[Picture], number: u16, speed: f32) -> Vec<[f32; 2]> {
    let turned = |d: f32| (d + 180.0).rem_euclid(360.0) - 180.0;
    let step = |two: &[Picture]| {
        let ((a, a_turn), (b, b_turn)) = (two[0].drawn[&number], two[1].drawn[&number]);
        let time = (two[1].time - two[0].time) as f32 * speed;
        [
            (b.x - a.x) / (WALK * time),
            turned(b_turn.y - a_turn.y) / (TURN * time),
        ]
    };
    film.windows(2).map(step).collect()
}

fn is_smooth(film: &[Picture], number: u16, speed: f32) {
    let steps = steps(film, number, speed);
    let mut parts = steps.iter().flatten();
    assert!(
        parts.all(|part| (0.9..1.1).contains(part)),
        "{number}: {steps:.2?}"
    );
}

/// The original client draws everything a tenth of a second late, between two places it knows.
/// It has to know them, whatever the rate of its updates is.
#[test]
fn the_past_is_as_smooth_as_the_present() {
    for rate in [20, 30, 60, 100] {
        let mut b = Bench::new();
        let mut p = b.join("A");
        p.send_stringcmd(&format!("setinfo cl_updaterate {rate}"));
        let bot = b.eng(|e| {
            e.set_cvar("sv_maxupdaterate", "101");
            e.keep_past(10.0);
            let bot = e.create_fake_client("Bot").unwrap();
            e.set_model(e.client_edict(bot), "models/ball.mdl");
            bot
        });
        b.server.game_mut().walk = true;
        let number = u16::from(bot) + 1;
        b.film(&mut p, 4.5);
        p.clear_messages();
        let updates = |p: &Probe| p.stats().full_updates + p.stats().delta_updates;
        let before = updates(&p);
        assert!(b.eng(|e| e.go_back(3.0, 2.0)).is_some());
        b.film(&mut p, 0.7);
        let back = b.film(&mut p, 0.7);
        let (came, asked) = ((updates(&p) - before) as f32, rate as f32 * 1.4);
        assert!((0.7..1.3).contains(&(came / asked)), "{came} at {rate}");
        is_smooth(&back, number, -2.0);
        is_smooth(&back, views(&p)[0], -2.0);
        b.film(&mut p, 3.0);
        assert!(b.eng(|e| e.going_back()).is_none());
        // One who is dead looks through the eyes of the other.
        b.eng(|e| {
            let id = e.client_edict(0);
            let v = e.ent_mut(id).unwrap();
            (v.health, v.deadflag, v.effects) = (0.0, 2, EF_NODRAW);
            assert!(e.watch_past(0, bot, 1.5, 1.5, 1.0));
        });
        b.film(&mut p, 0.4);
        is_smooth(&b.film(&mut p, 0.8), number, 1.0);
    }
}

#[test]
fn a_player_who_came_or_went_is_not_part_of_the_past() {
    let mut b = Bench::new();
    let mut a = b.join("A");
    let mut gone = b.join("B");
    b.eng(|e| e.keep_past(20.0));
    b.run(&mut [&mut a, &mut gone], 2.0);
    gone.send_stringcmd("dropclient");
    b.run(&mut [&mut a, &mut gone], 0.5);
    assert_eq!(b.server.client_state(1), ClientState::Free);
    let mut c = b.join("C");
    assert_eq!(b.server.client_state(1), ClientState::Active);
    b.run(&mut [&mut a, &mut c], 0.5);
    let id = b.eng(|e| e.client_edict(1));
    b.eng(|e| e.ent_mut(id).unwrap().health = 77.0);
    let seconds = b.eng(|e| e.go_back(4.0, 8.0)).unwrap();
    // One more comes while everybody looks.
    let mut d = b.join("D");
    b.run(&mut [&mut a, &mut c, &mut d], 1.0);
    assert_eq!(b.server.game().restored, [(seconds, 0b1110)]);
    assert_eq!(b.eng(|e| e.ent(id).map(|v| v.health)), Some(77.0));
    for p in [&a, &c, &d] {
        assert_eq!(p.state(), &ProbeState::InGame);
    }
    b.run(&mut [&mut a, &mut c, &mut d], 1.0);
    assert_eq!(b.server.client_count(), 3);
}

#[test]
fn a_round_start_and_a_map_change_are_walls() {
    let mut b = Bench::new();
    let mut p = b.join("A");
    b.eng(|e| e.keep_past(20.0));
    b.run(&mut [&mut p], 3.0);
    b.eng(|e| e.close_past());
    assert_eq!(b.eng(|e| e.go_back(2.0, 1.0)), None);
    b.run(&mut [&mut p], 1.0);
    let seconds = b.eng(|e| e.go_back(5.0, 4.0)).unwrap();
    assert!(seconds <= 1.01, "{seconds}");
    b.run(&mut [&mut p], 0.1);
    assert!(b.server.clock() > b.server.sv_time());
    b.server.change_map(ServerMap::stub("next"));
    assert_eq!(b.eng(|e| (e.going_back(), e.past_kept())), (None, 0.0));
    assert_eq!(b.server.clock(), b.server.sv_time());
}

#[test]
fn a_plugin_s_own_entity_stays_out_of_it() {
    let mut b = Bench::new();
    let mut p = b.join("A");
    b.eng(|e| e.keep_past(20.0));
    let removed = b.eng(|e| {
        let id = e.create_entity("removed").unwrap();
        e.keep_out_of_past(id);
        id
    });
    b.run(&mut [&mut p], 2.0);
    let (made, trigger) = b.eng(|e| {
        e.remove_entity(removed);
        let id = e.create_entity("made").unwrap();
        e.keep_out_of_past(id);
        e.ent_mut(id).unwrap().nextthink = e.time() + 5.0;
        let trigger = e.create_entity("trigger").unwrap();
        e.ent_mut(trigger).unwrap().solid = SOLID_TRIGGER;
        (id, trigger)
    });
    let due = b.server.sv_time() + 5.0;
    b.run(&mut [&mut p], 1.0);
    let seconds = b.eng(|e| e.go_back(2.0, 8.0)).unwrap();
    b.run(&mut [&mut p], 1.0);
    assert!(b.eng(|e| e.ent(removed).is_none() && e.ent(trigger).is_none()));
    let think = b.eng(|e| e.ent(made).unwrap().nextthink);
    assert!((think - (due - seconds)).abs() < 0.001, "{think}");
}

#[test]
fn a_plugin_s_entity_goes_back_when_it_is_asked_to() {
    let mut b = Bench::new();
    let mut p = b.join("A");
    b.eng(|e| e.keep_past(20.0));
    let make = |e: &mut EngineApi<'_>, name: &str| {
        let id = e.create_entity(name).unwrap();
        e.keep_out_of_past(id);
        e.ent_mut(id).unwrap().health = 10.0;
        id
    };
    let (removed, moved, own) = b.eng(|e| {
        let all = (make(e, "removed"), make(e, "moved"), make(e, "own"));
        e.take_into_past(all.0);
        e.take_into_past(all.1);
        all
    });
    b.run(&mut [&mut p], 2.0);
    let made = b.eng(|e| {
        e.remove_entity(removed);
        e.remove_entity(own);
        e.ent_mut(moved).unwrap().health = 5.0;
        let made = make(e, "made");
        e.take_into_past(made);
        assert!(e.may_come_back(removed) && !e.may_come_back(own) && !e.may_come_back(made));
        made
    });
    b.run(&mut [&mut p], 1.0);
    assert!(b.eng(|e| e.go_back(2.0, 8.0)).is_some());
    b.run(&mut [&mut p], 1.0);
    b.eng(|e| {
        assert_eq!(e.ent(removed).unwrap().health, 10.0);
        assert_eq!(e.ent(moved).unwrap().health, 10.0);
        assert!(e.ent(made).is_none() && e.ent(own).is_none());
        e.remove_entity(removed);
        e.close_past();
        assert!(!e.may_come_back(removed), "nobody goes back past the wall");
    });
}

#[test]
fn it_can_stop_on_the_way_and_a_spectator_flies_on() {
    let mut b = Bench::new();
    let mut a = b.join("A");
    let mut s = b.join("S");
    b.eng(|e| {
        e.keep_past(20.0);
        let id = e.client_edict(1);
        let v = e.ent_mut(id).unwrap();
        (v.iuser1, v.solid) = (3, SOLID_NOT);
    });
    b.run(&mut [&mut a, &mut s], 6.0);
    s.clear_messages();
    b.eng(|e| e.go_back(4.0, 1.0)).unwrap();
    let before = b.server.game().commands_run;
    b.run(&mut [&mut a, &mut s], 1.0);
    assert!(
        b.server.game().commands_run > before,
        "the spectator still moves"
    );
    assert_eq!(views(&s), [] as [u16; 0]);
    b.eng(|e| e.stop_going_back());
    b.run(&mut [&mut a, &mut s], 1.0);
    let restored = &b.server.game().restored;
    assert_eq!(restored.len(), 1);
    assert!((0.4..1.6).contains(&restored[0].0), "{restored:?}");
    assert_eq!(restored[0].1 & 0b10, 0b10);
}

#[test]
fn one_client_sees_the_past_through_other_eyes() {
    let mut b = Bench::new();
    let mut victim = b.join("Victim");
    let mut killer = b.join("Killer");
    b.eng(|e| {
        e.keep_past(20.0);
        let id = e.client_edict(1);
        let v = e.ent_mut(id).unwrap();
        (v.viewmodel, v.v_angle) = (1, Vec3::new(10.0, 90.0, 0.0));
        e.set_client_key(0, "model", "leet");
    });
    b.run(&mut [&mut victim, &mut killer], 1.0);
    b.server.game_mut().explode = true;
    b.run(&mut [&mut victim, &mut killer], 1.0);
    let me = b.eng(|e| e.client_edict(0));
    b.eng(|e| {
        let v = e.ent_mut(me).unwrap();
        (v.health, v.deadflag, v.effects) = (0.0, 2, EF_NODRAW);
    });
    b.run(&mut [&mut victim, &mut killer], 0.5);
    victim.clear_messages();
    killer.clear_messages();
    let then = b.server.sv_time() - 2.0;
    assert!(b.eng(|e| e.watch_past(0, 1, 2.0, 1.0, 1.0)));
    b.run(&mut [&mut victim, &mut killer], 0.5);
    // In first person, behind the killer's eyes, half a second into it.
    let data = victim.client_data().unwrap();
    assert_eq!((data.iuser1, data.iuser2, data.viewmodel), (4, 2, 1));
    let x = ((then + 0.5) * 100.0) as f32;
    assert!((data.origin.x - x).abs() < 6.0, "{} {x}", data.origin.x);
    // The own body is there under another number that wears the own model.
    let shown = victim.entities();
    assert!(shown[&1].effects & EF_NODRAW != 0);
    let body = shown
        .values()
        .find(|e| (3..=4).contains(&e.number))
        .unwrap();
    assert_eq!((body.origin.y, body.effects & EF_NODRAW), (0.0, 0));
    let number = body.number as u8 - 1;
    let info = &victim.userinfos()[&number];
    assert!(info.contains("\\model\\leet"), "{info}");
    // The others see nothing of it.
    let now = (b.server.sv_time() * 100.0) as f32;
    assert!((ball_x(&killer, b.ball().index) - now).abs() < 10.0);
    b.run(&mut [&mut victim, &mut killer], 0.7);
    // The noise of that second was heard again, by the victim only.
    let noisy = |p: &Probe| {
        let loud =
            |m: &&SvcMessage| matches!(m, SvcMessage::Sound(_) | SvcMessage::TempEntity { .. });
        p.messages().iter().filter(loud).count()
    };
    assert_eq!((noisy(&victim), noisy(&killer)), (2, 0));
    assert!(b.eng(|e| e.watching_past(0)).is_none());
    assert_eq!(victim.client_data().unwrap().iuser1, 0);
    assert!(
        victim
            .userinfos()
            .get(&number)
            .is_none_or(|i| !i.contains("leet"))
    );
    assert_eq!(b.server.game().views, [(0, Some(1)), (0, None)]);
}

#[test]
fn a_kill_cam_ends_with_a_button_or_a_respawn() {
    let mut b = Bench::new();
    let mut victim = b.join("Victim");
    let mut killer = b.join("Killer");
    b.eng(|e| e.keep_past(20.0));
    b.run(&mut [&mut victim, &mut killer], 2.0);
    let me = b.eng(|e| e.client_edict(0));
    let life = |health: f32, dead: i32| {
        move |e: &mut EngineApi<'_>| {
            let v = e.ent_mut(me).unwrap();
            (v.health, v.deadflag) = (health, dead);
        }
    };
    b.eng(life(0.0, 2));
    assert!(b.eng(|e| e.watch_past(0, 1, 1.5, 10.0, 1.0)));
    b.run(&mut [&mut victim, &mut killer], 0.2);
    assert!(b.eng(|e| e.watching_past(0)).is_some());
    victim.queue_cmd(GoldSrcUserCmd {
        msec: 10,
        buttons: 1,
        ..Default::default()
    });
    b.run(&mut [&mut victim, &mut killer], 0.2);
    assert!(b.eng(|e| e.watching_past(0)).is_none());

    assert!(b.eng(|e| e.watch_past(0, 1, 1.5, 10.0, 1.0)));
    b.run(&mut [&mut victim, &mut killer], 0.2);
    b.eng(life(100.0, 0));
    b.run(&mut [&mut victim, &mut killer], 0.1);
    assert!(b.eng(|e| e.watching_past(0)).is_none());
    // Not for a bot, an empty slot, or through an empty one.
    assert!(!b.eng(|e| e.watch_past(3, 1, 1.0, 1.0, 1.0)));
    assert!(!b.eng(|e| e.watch_past(0, 3, 1.0, 1.0, 1.0)));
}

#[test]
fn a_kill_cam_does_not_begin_before_the_killer_lived() {
    let mut b = Bench::new();
    let mut victim = b.join("Victim");
    let mut killer = b.join("Killer");
    b.eng(|e| e.keep_past(20.0));
    let life = |b: &mut Bench, slot: u8, health: f32| {
        b.eng(|e| {
            let id = e.client_edict(slot);
            let v = e.ent_mut(id).unwrap();
            (v.health, v.deadflag) = (health, if health > 0.0 { 0 } else { 2 });
        });
    };
    life(&mut b, 1, 0.0);
    b.run(&mut [&mut victim, &mut killer], 2.0);
    life(&mut b, 1, 100.0);
    b.run(&mut [&mut victim, &mut killer], 1.0);
    life(&mut b, 0, 0.0);
    assert!(b.eng(|e| e.watch_past(0, 1, 2.5, 2.5, 1.0)));
    let left = b.eng(|e| e.watching_past(0)).unwrap();
    assert!((left - 1.0).abs() < 0.05, "{left}");
    // Through the eyes of a dead one there is nothing better to see.
    life(&mut b, 1, 0.0);
    b.run(&mut [&mut victim, &mut killer], 1.0);
    assert!(b.eng(|e| e.watch_past(0, 1, 2.5, 2.5, 1.0)));
    let left = b.eng(|e| e.watching_past(0)).unwrap();
    assert!((left - 2.5).abs() < 0.05, "{left}");
}
