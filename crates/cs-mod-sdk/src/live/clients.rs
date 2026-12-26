//! Clients: commands, what they have set, what they see and hear.

use cs_mod_api::LiveValue;

use super::{Answer, Entity, ask};
use crate::{HostBridge, Player};

/// What a player looks at.
#[derive(Debug, Clone, Copy)]
pub struct Aim {
    /// `None` when nothing was hit.
    pub entity: Option<Entity>,
    pub hitgroup: i32,
    pub distance: f32,
}

/// Who hurt a player last, with what and where.
#[derive(Debug, Clone, Copy)]
pub struct Attacker {
    /// `None` for the world, or for nobody since the player came.
    pub player: Option<Player>,
    pub weapon: i32,
    pub hitplace: i32,
}

/// The fields of `set_rendering`, as they are.
#[derive(Debug, Clone, Copy)]
pub struct Rendering {
    pub fx: i32,
    pub color: [f32; 3],
    pub mode: i32,
    pub amount: i32,
}

macro_rules! reads {
    ($($(#[$doc:meta])* $name:ident: $live:literal -> $type:ty;)*) => {
        impl Player {
            $($(#[$doc])* pub fn $name(self, host: &mut impl HostBridge) -> Answer<$type> {
                ask(host, $live, &[self.live()])
            })*
        }
    };
}

reads! {
    userid: "player_userid" -> i32;
    /// Its id (`steamid`) is known.
    authorized: "player_authorized" -> bool;
    /// Connected, not yet in the game.
    connecting: "player_connecting" -> bool;
    /// Seconds since it connected.
    time_connected: "player_time_connected" -> f32;
    time_in_game: "player_time_in_game" -> f32;
    is_hltv: "player_hltv" -> bool;
    godmode: "player_godmode" -> bool;
    /// The buttons (`IN_*` bits) of the command that ran last.
    buttons: "player_buttons" -> i32;
    /// In its think those of the command before: what is new was just pressed.
    old_buttons: "player_old_buttons" -> i32;
    noclip: "player_noclip" -> bool;
    gravity: "player_gravity" -> f32;
    maxspeed: "player_maxspeed" -> f32;
    footsteps: "player_footsteps" -> bool;
    /// The name of the player model.
    model: "player_model" -> String;
    submodel: "player_submodel" -> i32;
    in_buyzone: "player_in_buyzone" -> bool;
    /// Carries the bomb and stands where it can be planted.
    can_plant: "player_can_plant" -> bool;
    vip: "player_vip" -> bool;
    has_shield: "player_has_shield" -> bool;
    has_primary: "player_has_primary" -> bool;
    has_bomb: "player_has_bomb" -> bool;
    /// The `CS_MAPZONE_*` bits the player stands in.
    zones: "player_zones" -> i32;
    fov: "player_fov" -> i32;
    /// The `CS_*_ZOOM` number.
    zoom: "player_zoom" -> i32;
    /// Has just killed a teammate.
    team_killer: "player_team_killer" -> bool;
    hostage_kills: "player_hostage_kills" -> i32;
    last_activity: "player_last_activity" -> f32;
}

impl Player {
    fn live(self) -> LiveValue {
        LiveValue::Entity(i64::from(self.0) + 1)
    }

    fn set(self, host: &mut impl HostBridge, name: &str, value: LiveValue) -> Answer<()> {
        ask(host, name, &[self.live(), value])
    }

    /// `kind` is a `CS_*_ZOOM`; `keep` holds it over shots and reloads.
    pub fn set_zoom(self, host: &mut impl HostBridge, kind: i32, keep: bool) -> Answer<()> {
        let args = [
            self.into(),
            LiveValue::Int(kind.into()),
            LiveValue::Int(keep.into()),
        ];
        ask(host, "player_set_zoom", &args)
    }

    pub fn set_vip(self, host: &mut impl HostBridge, vip: bool) -> Answer<()> {
        self.set(host, "player_set_vip", LiveValue::Int(vip.into()))
    }

    pub fn set_has_bomb(self, host: &mut impl HostBridge, has: bool) -> Answer<()> {
        self.set(host, "player_set_has_bomb", LiveValue::Int(has.into()))
    }

    /// `cs_set_user_tked`: the mark, and `subtract` frags taken.
    pub fn set_team_killer(
        self,
        host: &mut impl HostBridge,
        on: bool,
        subtract: i32,
    ) -> Answer<()> {
        let args = [
            self.live(),
            LiveValue::Int(on.into()),
            LiveValue::Int(subtract.into()),
        ];
        ask(host, "player_set_team_killer", &args)
    }

    pub fn set_hostage_kills(self, host: &mut impl HostBridge, kills: i32) -> Answer<()> {
        self.set(
            host,
            "player_set_hostage_kills",
            LiveValue::Int(kills.into()),
        )
    }

    pub fn set_last_activity(self, host: &mut impl HostBridge, time: f32) -> Answer<()> {
        self.set(host, "player_set_last_activity", LiveValue::Float(time))
    }

    pub fn set_submodel(self, host: &mut impl HostBridge, body: u8) -> Answer<()> {
        self.set(host, "player_set_submodel", LiveValue::Int(body.into()))
    }

    pub fn rendering(self, host: &mut impl HostBridge) -> Answer<Rendering> {
        let all: Vec<LiveValue> = ask(host, "player_rendering", &[self.live()])?;
        match all.as_slice() {
            [
                LiveValue::Int(fx),
                LiveValue::Vec3(color),
                LiveValue::Int(mode),
                LiveValue::Int(amount),
            ] => Ok(Rendering {
                fx: *fx as i32,
                color: *color,
                mode: *mode as i32,
                amount: *amount as i32,
            }),
            _ => Err("`player_rendering` answered with something else".to_string()),
        }
    }

    pub fn last_attacker(self, host: &mut impl HostBridge) -> Answer<Attacker> {
        let all: Vec<LiveValue> = ask(host, "player_last_attacker", &[self.live()])?;
        match all.as_slice() {
            [by, LiveValue::Int(weapon), LiveValue::Int(hitplace)] => Ok(Attacker {
                player: match by {
                    LiveValue::Int(slot) => Some(Player(*slot as u8)),
                    _ => None,
                },
                weapon: *weapon as i32,
                hitplace: *hitplace as i32,
            }),
            _ => Err("`player_last_attacker` answered with something else".to_string()),
        }
    }

    /// What it looks at, up to `range` units away.
    pub fn aiming_at(self, host: &mut impl HostBridge, range: f32) -> Answer<Aim> {
        let args = [self.live(), LiveValue::Float(range)];
        let all: Vec<LiveValue> = ask(host, "player_aim", &args)?;
        match all.as_slice() {
            [hit, LiveValue::Int(hitgroup), LiveValue::Float(distance)] => Ok(Aim {
                entity: match hit {
                    LiveValue::Entity(e) => Some(Entity(*e)),
                    _ => None,
                },
                hitgroup: *hitgroup as i32,
                distance: *distance,
            }),
            _ => Err("`player_aim` answered with something else".to_string()),
        }
    }

    /// Whether this player hears the voice of `other`.
    pub fn hears(self, host: &mut impl HostBridge, other: Player) -> Answer<bool> {
        ask(host, "player_hears", &[self.live(), other.live()])
    }

    pub fn set_hears(
        self,
        host: &mut impl HostBridge,
        other: Player,
        listen: bool,
    ) -> Answer<bool> {
        let args = [self.live(), other.live(), LiveValue::Int(listen.into())];
        ask(host, "player_set_hears", &args)
    }

    /// A key of its userinfo, "" when it has none.
    pub fn info(self, host: &mut impl HostBridge, key: &str) -> Answer<String> {
        let args = [self.live(), LiveValue::Text(key.to_string())];
        ask(host, "player_info", &args)
    }

    pub fn set_info(self, host: &mut impl HostBridge, key: &str, value: &str) -> Answer<()> {
        let args = [
            self.live(),
            LiveValue::Text(key.to_string()),
            LiveValue::Text(value.to_string()),
        ];
        ask(host, "player_set_info", &args)
    }

    /// Admin flags as letters: replaces them.
    pub fn set_flags(self, host: &mut impl HostBridge, letters: &str) -> Answer<()> {
        self.set(
            host,
            "player_set_flags",
            LiveValue::Text(letters.to_string()),
        )
    }

    pub fn add_flags(self, host: &mut impl HostBridge, letters: &str) -> Answer<()> {
        self.set(
            host,
            "player_add_flags",
            LiveValue::Text(letters.to_string()),
        )
    }

    pub fn remove_flags(self, host: &mut impl HostBridge, letters: &str) -> Answer<()> {
        self.set(
            host,
            "player_remove_flags",
            LiveValue::Text(letters.to_string()),
        )
    }
}

/// An admin as a line of `users.ini`: who, the access letters, the password and the account
/// letters; the last two may be empty. Takes effect when the player comes.
pub fn add_admin(
    host: &mut impl HostBridge,
    auth: &str,
    access: &str,
    password: &str,
    account: &str,
) -> Answer<()> {
    let args = [auth, access, password, account].map(|t| LiveValue::Text(t.to_string()));
    ask(host, "admin_add", &args)
}

/// Takes every admin off the list, the ones of the server's files too.
pub fn flush_admins(host: &mut impl HostBridge) -> Answer<()> {
    ask(host, "admin_flush", &[])
}
