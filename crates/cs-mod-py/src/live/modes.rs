//! The class `GameMode`: sides, a countdown, who wins and what happens to the dead.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "GameMode",
        new: Some(new),
        methods: &[
            Method(
                "side",
                "mode_side",
                &["name", "player_class", "team", "first", "text", "sound"],
                from_live,
            ),
            Method("on_round", "mode_on_round", &["func"], from_live),
            Method("on_countdown", "mode_on_countdown", &["func"], from_live),
            Method("on_begin", "mode_on_begin", &["func"], from_live),
            Method("on_infect", "mode_on_infect", &["func"], from_live),
            Method("on_end", "mode_on_end", &["func"], from_live),
            Method("start", "mode_start", &[], from_live),
            Method("stop", "mode_stop", &[], yes_no),
            Method("running", "mode_running", &[], yes_no),
            Method("win", "mode_win", &["side", "text", "sound"], yes_no),
            Method("put", "mode_put", &["player", "side"], from_live),
            Method("side_of", "mode_side_of", &["player"], from_live),
            Method("players", "mode_players", &["side"], from_live),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `GameMode("Infection", countdown=10, ...)`
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let params = [
        ("name", None),
        ("countdown", None),
        ("time_wins", None),
        ("respawn", None),
        ("respawn_as", None),
        ("infect", None),
        ("last_side_wins", None),
        ("auto", None),
        ("round_ends", None),
    ];
    let args = fields(vm, "GameMode", &params, args, kwargs)?;
    call(vm, host, "mode_open", &args)?;
    Ok(args[0].clone())
}
