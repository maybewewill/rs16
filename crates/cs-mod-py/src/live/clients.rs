//! Clients: commands, what they have set, what they see and hear.

use cs_mod_host::live::LiveValue;

use super::{Answer, Attr, Method, Topic, from_live, yes_no};
use crate::error::PyError;
use crate::value::{HeapObj, NativeObjKind, PyVal};
use crate::vm::PyVm;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method(
            "add_admin",
            "admin_add",
            &["auth", "access", "password?", "account?"],
            from_live,
        ),
        Method("flush_admins", "admin_flush", &[], from_live),
    ],
    player: &[
        Method("aiming_at", "player_aim", &["distance?"], tuple),
        Method("hears", "player_hears", &["other"], yes_no),
        Method(
            "set_hears",
            "player_set_hears",
            &["other", "listen?"],
            yes_no,
        ),
        Method("set_zoom", "player_set_zoom", &["kind", "keep?"], from_live),
        Method("info", "player_info", &["key"], from_live),
        Method("set_info", "player_set_info", &["key", "value"], from_live),
        Method(
            "set_team_killer",
            "player_set_team_killer",
            &["on?", "subtract?"],
            from_live,
        ),
        Method("set_flags", "player_set_flags", &["flags"], from_live),
        Method("add_flags", "player_add_flags", &["flags"], from_live),
        Method("remove_flags", "player_remove_flags", &["flags"], from_live),
    ],
    player_attrs: &[
        read("userid", "player_userid", from_live),
        read("authorized", "player_authorized", yes_no),
        read("connecting", "player_connecting", yes_no),
        read("time_connected", "player_time_connected", from_live),
        read("time_in_game", "player_time_in_game", from_live),
        read("is_hltv", "player_hltv", yes_no),
        read("buttons", "player_buttons", from_live),
        read("old_buttons", "player_old_buttons", from_live),
        read("view_angles", "player_view_angles", from_live),
        read("look_dir", "player_look_dir", from_live),
        // Written by the old fields of a player, so no setter here.
        read("godmode", "player_godmode", yes_no),
        read("noclip", "player_noclip", yes_no),
        read("gravity", "player_gravity", from_live),
        read("maxspeed", "player_maxspeed", from_live),
        read("footsteps", "player_footsteps", yes_no),
        read("model", "player_model", from_live),
        read("rendering", "player_rendering", rendering),
        read("in_buyzone", "player_in_buyzone", yes_no),
        read("can_plant", "player_can_plant", yes_no),
        read("has_shield", "player_has_shield", yes_no),
        read("has_primary", "player_has_primary", yes_no),
        read("zones", "player_zones", from_live),
        read("fov", "player_fov", from_live),
        both("zoom", "player_zoom", "player_set_zoom", from_live),
        read("last_attacker", "player_last_attacker", attacker),
        both("vip", "player_vip", "player_set_vip", yes_no),
        both("has_bomb", "player_has_bomb", "player_set_has_bomb", yes_no),
        both(
            "team_killer",
            "player_team_killer",
            "player_set_team_killer",
            yes_no,
        ),
        both(
            "hostage_kills",
            "player_hostage_kills",
            "player_set_hostage_kills",
            from_live,
        ),
        both(
            "last_activity",
            "player_last_activity",
            "player_set_last_activity",
            from_live,
        ),
        both(
            "submodel",
            "player_submodel",
            "player_set_submodel",
            from_live,
        ),
    ],
    ..Topic::EMPTY
};

const fn read(name: &'static str, get: &'static str, answer: Answer) -> Attr {
    both(name, get, "", answer)
}

const fn both(name: &'static str, get: &'static str, set: &'static str, answer: Answer) -> Attr {
    Attr {
        name,
        get,
        set,
        answer,
    }
}

/// A list of the answer as a tuple.
pub(super) fn tuple(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(all) = value else {
        return from_live(vm, value);
    };
    let mut items = Vec::with_capacity(all.len());
    for value in all {
        items.push(from_live(vm, value)?);
    }
    Ok(PyVal::tuple(items))
}

/// The color is whole numbers, as `set_rendering` takes them.
fn rendering(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(mut all) = value else {
        return from_live(vm, value);
    };
    let mut items = Vec::with_capacity(all.len());
    for value in all.drain(..) {
        items.push(match value {
            LiveValue::Vec3(rgb) => PyVal::tuple(
                rgb.iter()
                    .map(|c| PyVal::Int(*c as i64))
                    .collect::<Vec<_>>(),
            ),
            value => from_live(vm, value)?,
        });
    }
    Ok(PyVal::tuple(items))
}

/// Who hurt the player last, with what and where: the first is a `Player` or `None`.
fn attacker(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(all) = value else {
        return from_live(vm, value);
    };
    let mut items = Vec::with_capacity(all.len());
    for (at, value) in all.into_iter().enumerate() {
        items.push(match value {
            LiveValue::Int(slot) if at == 0 => {
                let player = NativeObjKind::Player(slot as u8);
                PyVal::Handle(vm.alloc(HeapObj::Native(player))?)
            }
            value => from_live(vm, value)?,
        });
    }
    Ok(PyVal::tuple(items))
}
