//! The class `Zone`: places on a map that know who is in them.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Zone",
        new: Some(new),
        methods: &[
            Method("on_enter", "zone_enter", &["func"], from_live),
            Method("on_leave", "zone_leave", &["func"], from_live),
            Method("on_inside", "zone_inside", &["func", "every"], from_live),
            Method("has", "zone_has", &["player"], yes_no),
            Method("players", "zone_players", &[], from_live),
            Method("places", "zone_places", &[], from_live),
            Method("add", "zone_add", &["corner", "other"], from_live),
            Method(
                "add_round",
                "zone_add_round",
                &["center", "radius", "height"],
                from_live,
            ),
            Method(
                "resize",
                "zone_resize",
                &["place", "radius", "seconds", "center"],
                yes_no,
            ),
            Method("remove", "zone_remove", &["place"], yes_no),
            Method("time", "zone_time", &[], seconds),
            Method(
                "show",
                "zone_show",
                &["player", "seconds", "color"],
                from_live,
            ),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// The server gives millionths of a second.
fn seconds(_: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    Ok(match value {
        LiveValue::Int(time) => PyVal::Float(time as f64 / 1e6),
        _ => PyVal::None,
    })
}

/// `Zone("name")`
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let args = fields(vm, "Zone", &[("name", None)], args, kwargs)?;
    call(vm, host, "zone_open", &args)?;
    Ok(args[0].clone())
}
