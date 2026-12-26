//! The class `Shop`: a menu of things with prices.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Shop",
        new: Some(new),
        methods: &[
            Method(
                "item",
                "shop_item",
                &[
                    "name",
                    "price",
                    "func",
                    "per_round",
                    "per_map",
                    "team",
                    "access",
                    "player_class",
                ],
                from_live,
            ),
            Method("show", "shop_show", &["player"], from_live),
            Method("buy", "shop_buy", &["player", "name"], from_live),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `Shop(title="Shop", command="/shop", currency=None, dead=False)`
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let params = [
        ("title", Some("Shop")),
        ("command", Some("/shop")),
        ("currency", None),
        ("dead", None),
    ];
    let args = fields(vm, "Shop", &params, args, kwargs)?;
    call(vm, host, "shop_open", &args)?;
    Ok(args[1].clone())
}
