//! The class `Skins`: models for players and weapons, chosen in a menu.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Skins",
        params: &["command?", "title?", "currency?"],
        new: Some(new),
        methods: &[
            Method(
                "add",
                "skins_add",
                &[
                    "name", "model?", "weapon?", "view?", "hand?", "world?", "team?", "access?",
                    "price?", "prize?",
                ],
                from_live,
            ),
            Method("show", "skins_show", &["player"], from_live),
            Method(
                "choose",
                "skins_choose",
                &["player", "name?", "weapon?"],
                from_live,
            ),
            Method("chosen", "skins_chosen", &["player", "weapon?"], from_live),
            Method("give", "skins_give", &["player", "name", "weapon?"], yes_no),
            Method("take", "skins_take", &["player", "name", "weapon?"], yes_no),
            Method("owns", "skins_owns", &["player", "name", "weapon?"], yes_no),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `Skins(command="/skins", title="Skins", currency=None)`
fn new(
    vm: &mut PyVm,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let args = fields(vm, args, &[("command", "/skins"), ("title", "Skins")])?;
    call(vm, host, "skins_open", &args)?;
    Ok(args[0].clone())
}
