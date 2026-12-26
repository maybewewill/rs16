// The weapons of players, and the planted bomb.

#pragma once

namespace cs16 {

/// One weapon of a player by its `CSW_*` id; every call asks the server.
struct Weapon {
    Player player;
    int32_t id;

    Weapon(Player p, int32_t weapon_id) : player(p), id(weapon_id) {}

    /// `list()` of 2: slot and id of the carried weapon (0: the one in the hands), or nothing.
    static live::Answer find(Player p, int32_t weapon_id = 0) {
        live::Args args = live::Args().entity(p.slot + 1);
        if (weapon_id == 0) {
            args.none();
        } else {
            args.integer(weapon_id);
        }
        return {"player_weapon", args};
    }

    int32_t clip() const { return number("weapon_clip"); }
    /// The ammunition beside the clip.
    int32_t reserve() const { return number("weapon_reserve"); }
    bool silenced() const { return number("weapon_silenced") != 0; }
    bool burst() const { return number("weapon_burst") != 0; }
    /// The number AMX Mod X plugins know it by.
    int32_t entity_number() const { return number("weapon_number"); }
    /// `text()`: the id given to `register_custom_weapon`; nothing for a weapon of the game.
    live::Answer custom() const { return {"weapon_custom", of()}; }

    bool set_clip(int32_t clip) const { return set("weapon_set_clip", clip); }
    bool set_reserve(int32_t amount) const { return set("weapon_set_reserve", amount); }
    bool set_silenced(bool on) const { return set("weapon_set_silenced", on); }
    bool set_burst(bool on) const { return set("weapon_set_burst", on); }

private:
    live::Args of() const { return live::Args().entity(player.slot + 1).integer(id); }
    int32_t number(StrView name) const {
        return static_cast<int32_t>(live::Answer(name, of()).integer());
    }
    bool set(StrView name, int64_t value) const {
        return live::Answer(name, of().integer(value)).ok;
    }
};

/// The weapon in the hands does nothing for so long.
inline bool hold_fire(Player p, float seconds) {
    return live::Answer("player_hold_fire", live::Args().entity(p.slot + 1).number(seconds)).ok;
}

/// The planted bomb and what is asked about it: `PlantedBomb::find().explode_time()`.
struct PlantedBomb {
    /// The handle of the entity; 0 for none.
    int64_t entity;

    static PlantedBomb find() {
        return {live::Answer("bomb", live::Args()).entity()};
    }
    float explode_time() const {
        return live::Answer("c4_explode_time", live::Args().entity(entity)).number();
    }
    bool set_explode_time(float time) const {
        return live::Answer("c4_set_explode_time", live::Args().entity(entity).number(time)).ok;
    }
    /// `integer()` is the slot of who defuses it; `ok` with nothing when nobody does.
    /// `false` throws away the time the defuser has spent.
    bool set_defusing(bool on) const {
        return live::Answer("c4_set_defusing", live::Args().entity(entity).integer(on)).ok;
    }
    live::Answer defuser() const { return {"c4_defuser", live::Args().entity(entity)}; }
};

} // namespace cs16
