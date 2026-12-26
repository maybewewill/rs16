// Clients: commands, what they have set, what they see and hear.

#pragma once

namespace cs16 {

/// What a plugin reads about a player and the few things it sets: `PlayerState(p).godmode()`.
/// Every call asks the server.
struct PlayerState {
    Player player;

    explicit PlayerState(Player p) : player(p) {}

    int32_t userid() const { return whole("player_userid"); }
    bool authorized() const { return whole("player_authorized") != 0; }
    bool connecting() const { return whole("player_connecting") != 0; }
    float time_connected() const { return number("player_time_connected"); }
    float time_in_game() const { return number("player_time_in_game"); }
    bool is_hltv() const { return whole("player_hltv") != 0; }
    bool godmode() const { return whole("player_godmode") != 0; }
    bool noclip() const { return whole("player_noclip") != 0; }
    float gravity() const { return number("player_gravity"); }
    float maxspeed() const { return number("player_maxspeed"); }
    bool footsteps() const { return whole("player_footsteps") != 0; }
    /// The buttons (`IN_*` bits) of the command that ran last.
    int32_t buttons() const { return whole("player_buttons"); }
    /// In its think those of the command before: what is new was just pressed.
    int32_t old_buttons() const { return whole("player_old_buttons"); }
    int32_t submodel() const { return whole("player_submodel"); }
    /// `model().text()`.
    live::Answer model() const { return ask("player_model"); }
    bool in_buyzone() const { return whole("player_in_buyzone") != 0; }
    bool can_plant() const { return whole("player_can_plant") != 0; }
    bool vip() const { return whole("player_vip") != 0; }
    bool has_shield() const { return whole("player_has_shield") != 0; }
    bool has_primary() const { return whole("player_has_primary") != 0; }
    bool has_bomb() const { return whole("player_has_bomb") != 0; }
    int32_t zones() const { return whole("player_zones"); }
    int32_t fov() const { return whole("player_fov"); }
    int32_t zoom() const { return whole("player_zoom"); }
    bool team_killer() const { return whole("player_team_killer") != 0; }
    int32_t hostage_kills() const { return whole("player_hostage_kills"); }
    float last_activity() const { return number("player_last_activity"); }

    /// `kind` is a `CS_*_ZOOM`; `keep` holds it over shots and reloads.
    bool set_zoom(int32_t kind, bool keep = false) const {
        return live::Answer("player_set_zoom", of().integer(kind).integer(keep)).ok;
    }
    bool set_vip(bool vip) const { return set("player_set_vip", vip); }
    bool set_has_bomb(bool has) const { return set("player_set_has_bomb", has); }
    /// `cs_set_user_tked`: the mark, and `subtract` frags taken.
    bool set_team_killer(bool on, int32_t subtract = 1) const {
        return live::Answer("player_set_team_killer", of().integer(on).integer(subtract)).ok;
    }
    bool set_hostage_kills(int32_t kills) const { return set("player_set_hostage_kills", kills); }
    bool set_submodel(int32_t body) const { return set("player_set_submodel", body); }
    bool set_last_activity(float time) const {
        return live::Answer("player_set_last_activity", of().number(time)).ok;
    }

    /// `list()` of 4: fx, `vec3()` colour, mode, amount.
    live::Answer rendering() const { return ask("player_rendering"); }
    /// `list()` of 3: the slot of the attacker or nothing, weapon, place of the hit.
    live::Answer last_attacker() const { return ask("player_last_attacker"); }
    /// `list()` of 3: `entity()` or nothing, hit group, distance.
    live::Answer aiming_at(float distance = 9999.0f) const {
        return {"player_aim", of().number(distance)};
    }

    bool hears(Player other) const {
        return live::Answer("player_hears", of().entity(other.slot + 1)).integer() != 0;
    }
    bool set_hears(Player other, bool listen = true) const {
        return live::Answer("player_set_hears", of().entity(other.slot + 1).integer(listen)).ok;
    }
    /// A key of its userinfo: `info(key).text()`.
    live::Answer info(StrView key) const { return {"player_info", of().text(key)}; }
    bool set_info(StrView key, StrView value) const {
        return live::Answer("player_set_info", of().text(key).text(value)).ok;
    }
    /// Admin flags as letters: replaces, adds, takes away.
    bool set_flags(StrView letters) const { return with("player_set_flags", letters); }
    bool add_flags(StrView letters) const { return with("player_add_flags", letters); }
    bool remove_flags(StrView letters) const { return with("player_remove_flags", letters); }

private:
    live::Args of() const { return live::Args().entity(player.slot + 1); }
    live::Answer ask(StrView name) const { return {name, of()}; }
    int32_t whole(StrView name) const { return static_cast<int32_t>(ask(name).integer()); }
    float number(StrView name) const { return ask(name).number(); }
    bool set(StrView name, int64_t value) const {
        return live::Answer(name, of().integer(value)).ok;
    }
    bool with(StrView name, StrView text) const { return live::Answer(name, of().text(text)).ok; }
};

/// An admin as a line of `users.ini`; it takes effect when the player comes.
inline bool add_admin(StrView auth, StrView access, StrView password = {}, StrView account = {}) {
    live::Args args;
    args.text(auth).text(access).text(password).text(account);
    return live::Answer("admin_add", args).ok;
}

/// Takes every admin off the list, the ones of the server's files too.
inline bool flush_admins() { return live::Answer("admin_flush", live::Args()).ok; }

} // namespace cs16
