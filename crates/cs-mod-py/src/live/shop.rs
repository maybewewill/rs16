//! The class `Shop`: a menu of things with prices.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Shop",
        params: &["title?", "command?", "currency?", "dead?"],
        new: Some(new),
        methods: &[
            Method(
                "item",
                "shop_item",
                &[
                    "name",
                    "price",
                    "func?",
                    "per_round?",
                    "per_map?",
                    "team?",
                    "access?",
                    "player_class?",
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
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let args = fields(vm, args, &[("title", "Shop"), ("command", "/shop")])?;
    call(vm, host, "shop_open", &args)?;
    Ok(args[1].clone())
}
