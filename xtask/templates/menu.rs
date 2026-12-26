//! {{name}}: /shop opens a menu with things to buy.

use cs_mod_sdk::{ArmorKind, HookAction, HookId, HookPhase, HostBridge, PaginatedMenu, Player};

cs_mod_sdk::cs16_wasm_host_bridge!();

/// What it is called and what it costs. A new line here needs a line in `give`, too.
const GOODS: [(&str, i32); 3] = [
    ("Full health", 1000),
    ("Armor and helmet", 800),
    ("HE grenade", 300),
];

fn give(host: &mut impl HostBridge, player: Player, number: usize) {
    match number {
        0 => player.set_health(host, 100.0),
        1 => player.set_armor(host, 100, ArmorKind::VestHelm),
        _ => player.give_item(host, "weapon_hegrenade"),
    };
}

pub fn init(host: &mut impl HostBridge) -> i32 {
    host.hook_register(HookId::PlayerSay, HookPhase::Pre, 0);
    0
}

pub fn on_say(host: &mut impl HostBridge) -> HookAction {
    let player = Player::new(host.hook_arg_i32(0) as u8);
    if host.hook_arg_str(0).as_deref() != Some("/shop") {
        return HookAction::Continue;
    }
    let money = player.money(host);
    let mut menu = PaginatedMenu::new("Shop", 0);
    for (name, price) in GOODS {
        // A line that is not enabled is grey, and its key does nothing.
        menu = menu.item_enabled(format!("{name} \\y${price}"), "", money >= price);
    }
    menu.display_to(host, player.slot(), 0, -1);
    HookAction::Supercede // the others do not see the command
}

pub fn on_menu(host: &mut impl HostBridge, _: i32, slot: u8, _: u32, item: i32) -> HookAction {
    let player = Player::new(slot);
    // Below 0 the player closed the menu.
    let Ok(number) = usize::try_from(item) else {
        return HookAction::Handled;
    };
    let Some((name, price)) = GOODS.get(number) else {
        return HookAction::Handled;
    };
    // The menu may have been open for a while: look again.
    if !player.is_alive(host) || player.money(host) < *price {
        player.say(host, "You cannot buy this now.");
        return HookAction::Handled;
    }
    player.add_money(host, -price, true);
    give(host, player, number);
    player.say(host, &format!("\x04{name}\x01 is yours."));
    HookAction::Handled
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [(HookId::PlayerSay, HookPhase::Pre) => on_say],
    menu: on_menu,
}
