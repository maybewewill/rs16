// Weapons of plugins: one of their own on the base of a weapon of the game. Permission `entities`.

#pragma once

namespace cs16 {

/// Fill in what differs from the base weapon and register it while the plugin starts:
/// `CustomWeapon thunder{"thunder", 26}; thunder.damage = 2; thunder.register_weapon();`
struct CustomWeapon {
    StrView id;
    /// `CSW_*` of the weapon it is made of.
    int32_t base;
    StrView name{};
    StrView v_model{}, p_model{}, w_model{};
    StrView fire_sound{}, reload_sound{}, deploy_sound{};
    // Factors against the base weapon; 0 leaves it as it is, as for all below.
    float damage = 0, fire_rate = 0, recoil = 0, spread = 0, knockback = 0;
    float reload_time = 0; // seconds
    float speed = 0;       // units per second
    int32_t clip = 0, reserve = 0, price = 0;

    bool register_weapon() const {
        live::Args args;
        args.text(id).integer(base);
        const StrView texts[] = {name,       v_model,      p_model,     w_model,
                                 fire_sound, reload_sound, deploy_sound};
        const char *const text_names[] = {"name",       "v_model",      "p_model",     "w_model",
                                          "fire_sound", "reload_sound", "deploy_sound"};
        for (int i = 0; i < 7; ++i) {
            if (!texts[i].empty()) {
                args.text(text_names[i]).text(texts[i]);
            }
        }
        const float ratios[] = {damage,    fire_rate,   recoil, spread,
                                knockback, reload_time, speed};
        const char *const ratio_names[] = {"damage",    "fire_rate",   "recoil", "spread",
                                           "knockback", "reload_time", "speed"};
        for (int i = 0; i < 7; ++i) {
            if (ratios[i] != 0) {
                args.text(ratio_names[i]).number(ratios[i]);
            }
        }
        const int32_t wholes[] = {clip, reserve, price};
        const char *const whole_names[] = {"clip", "reserve", "price"};
        for (int i = 0; i < 3; ++i) {
            if (wholes[i] != 0) {
                args.text(whole_names[i]).integer(wholes[i]);
            }
        }
        return live::Answer("custom_weapon_add", args).ok;
    }

    /// `func(player)` after every shot.
    bool on_shot(void (*func)(Player)) const {
        return listen("custom_weapon_on_shot",
                      {reinterpret_cast<live::AnyFunc>(func),
                       [](live::AnyFunc f, live::Answer &args) {
                           reinterpret_cast<void (*)(Player)>(f)(live::player(args));
                           return Reply();
                       }});
    }

    /// `func(attacker, victim, damage, hit_group)` for every player it hurts.
    bool on_hit(void (*func)(Player, Player, float, int32_t)) const {
        return listen("custom_weapon_on_hit",
                      {reinterpret_cast<live::AnyFunc>(func),
                       [](live::AnyFunc f, live::Answer &args) {
                           Player attacker = live::player(args);
                           Player victim = live::player(args);
                           float damage = args.number();
                           auto hit_group = static_cast<int32_t>(args.integer());
                           reinterpret_cast<void (*)(Player, Player, float, int32_t)>(f)(
                               attacker, victim, damage, hit_group);
                           return Reply();
                       }});
    }

private:
    bool listen(StrView call, live::Func func) const {
        int32_t number = live::keep(func);
        if (number == 0 || !live::Answer(call, live::Args().text(id).integer(number)).ok) {
            live::drop(number);
            return false;
        }
        return true;
    }
};

/// The player pays the price and gets the weapon; `false` without the money.
inline bool buy_custom_weapon(const Player &player, StrView id) {
    live::Args args = live::Args().entity(player.slot + 1).text(id);
    return live::Answer("custom_weapon_buy", args).integer() != 0;
}

} // namespace cs16
