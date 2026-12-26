// What the game knows of a weapon or a piece of equipment.

#pragma once

namespace cs16 {

struct ItemInfo {
    /// The number, `CSW_*` for a weapon.
    int32_t id = 0;
    /// The class of its entity; empty for night vision and ammo.
    StrView name;
    /// The names of the buy command; empty for what is not sold.
    StrView alias;
    StrView other_alias;
    /// `pistol`, `grenade`, `smg`, `shotgun`, `machinegun`, `rifle`, `sniper`, `knife`, `c4`,
    /// `shield` or `equipment`.
    StrView kind;
    /// What follows is 0 for what is no gun.
    int32_t price = 0;
    int32_t clip_price = 0;
    /// Rounds that come with one bought clip.
    int32_t clip_bought = 0;
    int32_t clip = 0;
    /// The most rounds a player carries for it.
    int32_t reserve = 0;
    /// The name of its ammo, `762Nato`.
    StrView ammo;
    /// Where it stands in the list of the HUD.
    int32_t slot = 0;
    int32_t position = 0;
    int32_t weight = 0;
    int32_t flags = 0;
};

/// The answer to give to `read_item`, by the number or by the name: `ak47`, `weapon_ak47`, `cv47`,
/// `item_kevlar`, `vest`.
inline live::Answer item(int32_t number) { return {"item_info", live::Args().integer(number)}; }
inline live::Answer item(StrView name) { return {"item_info", live::Args().text(name)}; }

/// False if the game has no such item. The texts live as long as the answer.
inline bool read_item(live::Answer &answer, ItemInfo &item) {
    if (!answer.ok || answer.list() != 15) return false;
    auto number = [&] { return static_cast<int32_t>(answer.integer()); };
    item.id = number();
    item.name = answer.text();
    item.alias = answer.text();
    item.other_alias = answer.text();
    item.kind = answer.text();
    item.price = number();
    item.clip_price = number();
    item.clip_bought = number();
    item.clip = number();
    item.reserve = number();
    item.ammo = answer.text();
    item.slot = number();
    item.position = number();
    item.weight = number();
    item.flags = number();
    return true;
}

} // namespace cs16
