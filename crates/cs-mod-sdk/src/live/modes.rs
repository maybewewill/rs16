//! Game modes: sides, a countdown, who wins and what happens to the dead.

use cs_mod_api::LiveValue;

use super::call::{Args, Reply, with_func};
use super::{Answer, ask, or_none};
use crate::bridge::HostBridge;
use crate::player::Player;

/// A mode by its name. One mode runs at a time; while it does, the ends of rounds are its own.
///
/// ```ignore
/// const MODE: GameMode = GameMode {
///     infect: true,
///     time_wins: "humans",
///     ..GameMode::named("Infection")
/// };
/// // While the module is loaded:
/// MODE.open(host)?;
/// MODE.side(host, Side { team: "ct", ..Side::named("humans") })?;
/// MODE.side(host, Side { class: "Zombie", team: "t", first: 1.0, ..Side::named("zombies") })?;
/// // Later:
/// MODE.start(host)?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GameMode {
    pub name: &'static str,
    /// Seconds after the freeze time until the sides are made.
    pub countdown: f32,
    /// The side that wins when the time of the round is over; empty for nobody.
    pub time_wins: &'static str,
    /// Seconds until the dead come back, 0 for never.
    pub respawn: f32,
    /// The side they come back on; empty for their own.
    pub respawn_as: &'static str,
    /// Whom a side with `first` would kill joins it instead.
    pub infect: bool,
    /// A side wins when nobody of the others lives.
    pub last_side_wins: bool,
    /// It starts with every map.
    pub auto: bool,
    /// The game ends rounds as usual, too.
    pub round_ends: bool,
}

/// A side of a mode. What is empty is as in the game.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Side<'a> {
    pub name: &'a str,
    /// A [`PlayerClass`](super::PlayerClass) of this module.
    pub class: &'a str,
    /// `t` or `ct`.
    pub team: &'a str,
    /// How many players begin on it: a number, or a part of all below 1. The others begin on the
    /// first side with 0.
    pub first: f32,
    /// What everybody reads and hears when it wins.
    pub text: &'a str,
    pub sound: &'a str,
}

impl<'a> Side<'a> {
    pub const fn named(name: &'a str) -> Self {
        Self {
            name,
            class: "",
            team: "",
            first: 0.0,
            text: "",
            sound: "",
        }
    }
}

impl GameMode {
    pub const fn named(name: &'static str) -> Self {
        Self {
            name,
            countdown: 10.0,
            time_wins: "",
            respawn: 0.0,
            respawn_as: "",
            infect: false,
            last_side_wins: true,
            auto: false,
            round_ends: false,
        }
    }

    pub fn open(&self, host: &mut impl HostBridge) -> Answer<()> {
        let args = [
            self.name.into(),
            self.countdown.into(),
            or_none(self.time_wins),
            self.respawn.into(),
            or_none(self.respawn_as),
            self.infect.into(),
            self.last_side_wins.into(),
            self.auto.into(),
            self.round_ends.into(),
        ];
        ask(host, "mode_open", &args)
    }

    pub fn side(&self, host: &mut impl HostBridge, side: Side<'_>) -> Answer<()> {
        let args = [
            self.name.into(),
            side.name.into(),
            or_none(side.class),
            or_none(side.team),
            side.first.into(),
            or_none(side.text),
            or_none(side.sound),
        ];
        ask(host, "mode_side", &args)
    }

    fn on<H: HostBridge>(
        &self,
        host: &mut H,
        call: &str,
        mut func: impl FnMut(&mut H, &mut Args) + 'static,
    ) -> Answer<()> {
        let func = move |host: &mut H, args: &mut Args| -> Reply {
            func(host, args);
            Reply::Nothing
        };
        with_func(host, call, vec![self.name.into()], 1, func).map(|_| ())
    }

    /// A round starts.
    pub fn on_round<H: HostBridge>(
        &self,
        host: &mut H,
        mut func: impl FnMut(&mut H) + 'static,
    ) -> Answer<()> {
        self.on(host, "mode_on_round", move |host, _| func(host))
    }

    /// Each second of the countdown, with what is left. Without it the server shows the number.
    pub fn on_countdown<H: HostBridge>(
        &self,
        host: &mut H,
        mut func: impl FnMut(&mut H, i32) + 'static,
    ) -> Answer<()> {
        self.on(host, "mode_on_countdown", move |host, args| {
            func(host, args.take().unwrap_or(0));
        })
    }

    /// The sides are made.
    pub fn on_begin<H: HostBridge>(
        &self,
        host: &mut H,
        mut func: impl FnMut(&mut H) + 'static,
    ) -> Answer<()> {
        self.on(host, "mode_on_begin", move |host, _| func(host))
    }

    /// The first player has joined the side of the second one.
    pub fn on_infect<H: HostBridge>(
        &self,
        host: &mut H,
        mut func: impl FnMut(&mut H, Player, Player) + 'static,
    ) -> Answer<()> {
        self.on(host, "mode_on_infect", move |host, args| {
            func(host, args.player(), args.player());
        })
    }

    /// The round is over; the name of the side that has won, or nobody.
    pub fn on_end<H: HostBridge>(
        &self,
        host: &mut H,
        mut func: impl FnMut(&mut H, Option<String>) + 'static,
    ) -> Answer<()> {
        self.on(host, "mode_on_end", move |host, args| {
            func(host, args.take());
        })
    }

    /// Starts it with a new round. An error when another mode runs.
    pub fn start(&self, host: &mut impl HostBridge) -> Answer<()> {
        ask(host, "mode_start", &[self.name.into()])
    }

    /// Gives the rounds back to the game. False when it did not run.
    pub fn stop(&self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "mode_stop", &[self.name.into()])
    }

    pub fn running(&self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "mode_running", &[self.name.into()])
    }

    /// Ends the round; `side` empty for a draw. What is empty of the others is as the side has it.
    pub fn win(
        &self,
        host: &mut impl HostBridge,
        side: &str,
        text: &str,
        sound: &str,
    ) -> Answer<bool> {
        let args = [
            self.name.into(),
            or_none(side),
            or_none(text),
            or_none(sound),
        ];
        ask(host, "mode_win", &args)
    }

    /// Changes the side of a player.
    pub fn put(&self, host: &mut impl HostBridge, player: Player, side: &str) -> Answer<()> {
        let args: [LiveValue; 3] = [self.name.into(), player.into(), side.into()];
        ask(host, "mode_put", &args)
    }

    pub fn side_of(&self, host: &mut impl HostBridge, player: Player) -> Answer<Option<String>> {
        ask(host, "mode_side_of", &[self.name.into(), player.into()])
    }

    /// The living players of a side, or of all when it is empty.
    pub fn players(&self, host: &mut impl HostBridge, side: &str) -> Answer<Vec<Player>> {
        ask(host, "mode_players", &[self.name.into(), or_none(side)])
    }
}
