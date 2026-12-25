//! The class `Skins`: models for players and weapons, chosen in a menu.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Skins",
        new: Some(new),
        methods: &[
            Method(
                "add",
                "skins_add",
                &[
                    "name", "model", "weapon", "view", "hand", "world", "team", "access",
                ],
                from_live,
            ),
            Method("show", "skins_show", &["player"], from_live),
            Method(
                "choose",
                "skins_choose",
                &["player", "name", "weapon"],
                from_live,
            ),
            Method("chosen", "skins_chosen", &["player", "weapon"], from_live),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `Skins(command="/skins", title="Skins")`
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let params = [("command", Some("/skins")), ("title", Some("Skins"))];
    let args = fields(vm, "Skins", &params, args, kwargs)?;
    call(vm, host, "skins_open", &args)?;
    Ok(args[0].clone())
}
