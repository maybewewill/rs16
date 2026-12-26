//! The structures of three forwards of fakemeta for plugins that name a member instead of its
//! number. The members are those of [`structs`](crate::structs).

use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState, GoldSrcUserCmd};

pub use crate::structs::Member;
use crate::structs::{client_member, command_member, entity_member};

/// What such a hook is about.
#[derive(Debug, Clone)]
pub enum Subject {
    /// The command of a player.
    Command(Box<GoldSrcUserCmd>),
    /// What a client is told of its own player.
    Client(Box<GoldSrcClientData>),
    /// What a client is told of an entity.
    Entity(Box<GoldSrcEntityState>),
}

impl Subject {
    fn all(&self) -> &'static [(&'static str, i32)] {
        match self {
            Self::Command(_) => COMMAND,
            Self::Client(_) => CLIENT,
            Self::Entity(_) => ENTITY,
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.all().iter().map(|(name, _)| *name)
    }

    pub fn member(&mut self, name: &str) -> Option<Member<'_>> {
        let number = self.all().iter().find(|m| m.0 == name)?.1;
        match self {
            Self::Command(command) => command_member(command, number),
            Self::Client(client) => client_member(client, number),
            Self::Entity(entity) => entity_member(entity, number),
        }
    }
}

const COMMAND: &[(&str, i32)] = &[
    ("lerp_msec", 0),
    ("msec", 1),
    ("viewangles", 2),
    ("forwardmove", 3),
    ("sidemove", 4),
    ("upmove", 5),
    ("lightlevel", 6),
    ("buttons", 7),
    ("impulse", 8),
    ("weaponselect", 9),
    ("impact_index", 10),
    ("impact_position", 11),
];

const CLIENT: &[(&str, i32)] = &[
    ("origin", 0),
    ("velocity", 1),
    ("viewmodel", 2),
    ("punchangle", 3),
    ("flags", 4),
    ("waterlevel", 5),
    ("view_ofs", 7),
    ("health", 8),
    ("in_duck", 9),
    ("weapons", 10),
    ("time_step_sound", 11),
    ("duck_time", 12),
    ("swim_time", 13),
    ("waterjumptime", 14),
    ("maxspeed", 15),
    ("fov", 16),
    ("weaponanim", 17),
    ("weapon_id", 18),
    ("ammo_shells", 19),
    ("ammo_nails", 20),
    ("ammo_cells", 21),
    ("ammo_rockets", 22),
    ("next_attack", 23),
    ("pushmsec", 25),
    ("deadflag", 26),
    ("physinfo", 27),
    ("iuser1", 28),
    ("iuser2", 29),
    ("iuser3", 30),
    ("iuser4", 31),
    ("fuser1", 32),
    ("fuser2", 33),
    ("fuser3", 34),
    ("vuser2", 37),
    ("vuser3", 38),
    ("vuser4", 39),
];

const ENTITY: &[(&str, i32)] = &[
    ("entity_type", 0),
    ("number", 1),
    ("origin", 4),
    ("angles", 5),
    ("modelindex", 6),
    ("sequence", 7),
    ("frame", 8),
    ("colormap", 9),
    ("skin", 10),
    ("solid", 11),
    ("effects", 12),
    ("scale", 13),
    ("eflags", 14),
    ("rendermode", 15),
    ("renderamt", 16),
    ("rendercolor", 17),
    ("renderfx", 18),
    ("movetype", 19),
    ("animtime", 20),
    ("framerate", 21),
    ("body", 22),
    ("controller", 23),
    ("blending", 24),
    ("mins", 26),
    ("maxs", 27),
    ("aiment", 28),
    ("owner", 29),
    ("friction", 30),
    ("gravity", 31),
    ("spectator", 35),
    ("weaponmodel", 36),
    ("gaitsequence", 37),
    ("basevelocity", 38),
    ("usehull", 39),
    ("startpos", 46),
    ("endpos", 47),
    ("impacttime", 48),
    ("starttime", 49),
    ("iuser4", 53),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_a_member() {
        let subjects = [
            Subject::Command(Box::default()),
            Subject::Client(Box::default()),
            Subject::Entity(Box::default()),
        ];
        for mut subject in subjects {
            let names: Vec<&str> = subject.names().collect();
            for name in names {
                assert!(subject.member(name).is_some(), "{name}");
            }
            assert!(subject.member("no_such_member").is_none());
        }
    }
}
