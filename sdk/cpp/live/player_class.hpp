// What a player can take and do: zombies, scouts, bosses.

#pragma once

namespace cs16 {

/// The player jumps where they look. False in the air.
inline bool leap(Player player, float speed = 600.0f, float up = 300.0f) {
    live::Args all;
    all.entity(player.edict_index()).number(speed).number(up);
    return live::Answer("player_leap", all).integer() != 0;
}

/// A class of players. What is 0 or empty is as in the game.
///
///     static const PlayerClass zombie{.name = "Zombie", .health = 1500, .only_knife = true};
///     // While the plugin is loaded:
///     zombie.open();
///     zombie.ability("Leap", "use", 8.0f, [](Player player) { return Reply(); });
///     // Later:
///     zombie.give(player);
struct PlayerClass {
    StrView name;
    float health = 0.0f;
    float armor = 0.0f;
    /// 250 is usual with the knife.
    float speed = 0.0f;
    /// 1 is usual.
    float gravity = 0.0f;
    /// The folder in `models/player`, or `"zombie"`: the server's own zombie, with claws.
    StrView model = {};
    /// Red, green and blue.
    Vec3 glow = {0, 0, 0};
    /// What each hit with the knife takes.
    float knife_damage = 0.0f;
    /// The file of the knife as the player sees it.
    StrView knife = {};
    /// The weapons they may have, like "ak47 deagle"; empty for all.
    StrView weapons = {};
    bool only_knife = false;
    /// It is not theirs any more in the next life.
    bool one_life = false;
    /// A command for the chat; the classes with the same one are in one menu.
    StrView menu = {};
    /// `t`, `ct`, or empty for both.
    StrView team = {};
    /// Letters of admin flags; empty for everybody.
    StrView access = {};
    /// The pitch of their cries, 100 is usual. With less they groan, too. 0 is 60 for the model
    /// "zombie" and 100 for all others.
    float voice = 0.0f;

    bool open() const {
        live::Args all = args();
        number(all, health);
        number(all, armor);
        number(all, speed);
        number(all, gravity);
        all.text_or_none(model);
        if (glow.x > 0.0f || glow.y > 0.0f || glow.z > 0.0f) {
            all.vec3(glow);
        } else {
            all.none();
        }
        number(all, knife_damage);
        if (only_knife) {
            all.text("");
        } else {
            all.text_or_none(weapons);
        }
        all.integer(!one_life).text_or_none(menu).text_or_none(team).text_or_none(access);
        all.text_or_none(knife);
        number(all, voice);
        return live::Answer("class_open", all).ok;
    }

    /// A player becomes one of them.
    bool on_begin(void (*func)(Player)) const { return on("class_begin", func); }
    /// A player is not one of them any more.
    bool on_end(void (*func)(Player)) const { return on("class_end", func); }
    /// One of them begins a new life.
    bool on_spawn(void (*func)(Player)) const { return on("class_spawn", func); }

    /// `key`: use, reload, attack2 or duck. When `func` gives back `false`, it does not have to
    /// wait `cooldown` seconds for the next time.
    bool ability(StrView what, StrView key, float cooldown, Reply (*func)(Player)) const {
        int32_t id = live::keep(
            {reinterpret_cast<live::AnyFunc>(func), [](live::AnyFunc f, live::Answer &args) {
                 return reinterpret_cast<Reply (*)(Player)>(f)(live::player(args));
             }});
        live::Args all = args();
        all.text(what).integer(id).text_or_none(key).number(cooldown);
        bool ok = id != 0 && live::Answer("class_ability", all).ok;
        if (!ok) {
            live::drop(id);
        }
        return ok;
    }

    /// Makes the player one of them, at once.
    bool give(Player player) const {
        return live::Answer("class_set", args().entity(player.edict_index())).ok;
    }
    /// Makes the player as in the game again. False when they were not one of them.
    bool take(Player player) const {
        return live::Answer("class_remove", args().entity(player.edict_index())).integer() != 0;
    }
    bool has(Player player) const {
        return live::Answer("class_has", args().entity(player.edict_index())).integer() != 0;
    }
    /// Opens the menu that the class is in.
    bool show(Player player) const {
        return live::Answer("class_show", args().entity(player.edict_index())).ok;
    }

private:
    live::Args args() const { return live::Args().text(name); }
    static void number(live::Args &all, float x) {
        if (x != 0.0f) {
            all.number(x);
        } else {
            all.none();
        }
    }
    bool on(StrView call, void (*func)(Player)) const {
        int32_t id = live::keep(live::for_player(func));
        bool ok = id != 0 && live::Answer(call, args().integer(id)).ok;
        if (!ok) {
            live::drop(id);
        }
        return ok;
    }
};

} // namespace cs16
