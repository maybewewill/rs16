//! A player at a client: walks, looks and shoots with user commands, and turns when the server
//! says so.

use cs_engine::{EdictId, EntVars};
use cs_probe::{ProbeClient, ProbeConfig, ProbeState};
use cs_proto48::delta::GoldSrcUserCmd;
use cs_proto48::messages::SvcMessage;
use cs_transport::{LoopbackEndpoint, PeerAddr};
use glam::Vec3;

use super::Bench;

pub const ATTACK: u16 = 1;
pub const FORWARD: u16 = 1 << 3;
pub const ATTACK2: u16 = 1 << 11;

pub struct Hand {
    pub probe: ProbeClient<LoopbackEndpoint>,
    pub view: Vec3,
    pub keys: u16,
    /// Every message since the last look.
    pub heard: Vec<SvcMessage>,
}

impl Hand {
    /// Joins, and lives when the first round has begun.
    pub fn join(b: &mut Bench) -> Self {
        let config = ProbeConfig {
            name: "Player".to_string(),
            steam_id: 76_561_197_960_265_729,
            cdkey_md5_hex: "0123456789abcdef0123456789abcdef".to_string(),
        };
        // This client has no files that the server could compare with its own.
        let _ = b.server.console_command("mp_consistency 0");
        let mut probe = ProbeClient::new(b.hub.connect(), PeerAddr::Loopback(0), config);
        for (key, value) in [
            ("rate", "100000"),
            ("cl_updaterate", "100"),
            ("cl_dlmax", "1024"),
        ] {
            probe.set_userinfo(key, value);
        }
        probe.connect();
        let mut hand = Self {
            probe,
            view: Vec3::ZERO,
            keys: 0,
            heard: Vec::new(),
        };
        // A map of the game has more to send than a small one.
        for _ in 0..20 {
            hand.run(b, 1.0);
            if *hand.probe.state() == ProbeState::InGame {
                break;
            }
        }
        for choice in ["jointeam 1", "joinclass 1"] {
            hand.probe.send_stringcmd(choice);
            hand.run(b, 0.5);
        }
        hand.run(b, 5.0);
        let state = hand.probe.state();
        assert!(hand.vars(b).health > 0.0, "did not come to life: {state:?}");
        hand
    }

    pub fn run(&mut self, b: &mut Bench, seconds: f64) {
        for _ in 0..(seconds * 100.0).round() as u32 {
            let forward = f32::from(u8::from(self.keys & FORWARD != 0));
            self.probe.queue_cmd(GoldSrcUserCmd {
                msec: 10,
                viewangles: self.view,
                forwardmove: 400.0 * forward,
                buttons: self.keys,
                ..Default::default()
            });
            self.probe.pump(b.now);
            for message in self.probe.messages() {
                match message {
                    SvcMessage::SetAngle(view) => self.view = *view,
                    SvcMessage::AddAngle(yaw) => self.view.y += yaw,
                    _ => {}
                }
                self.heard.push(message.clone());
            }
            self.probe.clear_messages();
            b.run(0.01);
        }
    }

    /// Presses keys for a moment.
    pub fn press(&mut self, b: &mut Bench, keys: u16) {
        self.keys |= keys;
        self.run(b, 0.05);
        self.keys &= !keys;
        self.run(b, 0.1);
    }

    pub fn say(&mut self, b: &mut Bench, text: &str) {
        self.probe.send_stringcmd(&format!("say {text}"));
        self.run(b, 1.0);
    }

    pub fn slot(&self) -> u8 {
        self.probe.player_slot().unwrap()
    }

    pub fn id(&self, b: &Bench) -> EdictId {
        let mut all = b.server.edicts().iter_live();
        let index = u16::from(self.slot()) + 1;
        all.find(|(id, _)| id.index == index).unwrap().0
    }

    /// The entity of the player on the server.
    pub fn vars(&self, b: &Bench) -> EntVars {
        b.server.edicts().get(self.id(b)).unwrap().vars.clone()
    }
}
