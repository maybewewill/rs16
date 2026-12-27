//! The class `PlayerClass`: what a player can take and do, a zombie for instance.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    player: &[Method("leap", "player_leap", &["speed?", "up?"], yes_no)],
    classes: &[Class {
        name: "PlayerClass",
        params: &[
            "name",
            "health?",
            "armor?",
            "speed?",
            "gravity?",
            "model?",
            "glow?",
            "knife_damage?",
            "weapons?",
            "keep?",
            "menu?",
            "team?",
            "access?",
            "knife?",
            "voice?",
        ],
        new: Some(new),
        methods: &[
            Method("on_begin", "class_begin", &["func"], from_live),
            Method("on_end", "class_end", &["func"], from_live),
            Method("on_spawn", "class_spawn", &["func"], from_live),
            Method(
                "ability",
                "class_ability",
                &["name", "func?", "key?", "cooldown?"],
                from_live,
            ),
            Method("give", "class_set", &["player"], from_live),
            Method("take", "class_remove", &["player"], yes_no),
            Method("has", "class_has", &["player"], yes_no),
            Method("players", "class_players", &[], from_live),
            Method("show", "class_show", &["player"], from_live),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `PlayerClass("Zombie", health=1500, ...)`; what is left out is as in the game.
fn new(
    vm: &mut PyVm,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let args = fields(vm, args, &[])?;
    call(vm, host, "class_open", &args)?;
    Ok(args[0].clone())
}
