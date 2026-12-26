// Cvars of the server.

#pragma once

namespace cs16 {

/// One cvar by its name, which must stay valid as long as this object: a literal does.
struct Cvar {
    StrView name;

    /// Makes a cvar; one that is there keeps its value. `min` and `max` are null for no limit.
    /// Works while the module is loaded. `flags` are `FCVAR_*` numbers.
    static Cvar create(StrView name, StrView value, StrView description = "", int32_t flags = 0,
                       const float *min = nullptr, const float *max = nullptr) {
        live::Args args;
        args.text(name).text(value).text(description).integer(flags);
        limit(limit(args, min), max);
        live::Answer("cvar_create", args);
        return {name};
    }

    /// Sets it at once; a value outside the limits becomes the limit.
    bool set(StrView value) const {
        return live::Answer("cvar_set", live::Args().text(name).text(value)).ok;
    }
    /// The number of the value, from the copy the callback has: no call of the server.
    float number() const { return cs16_cvar_get_f32(name.data(), name.i32_len()); }
    int32_t integer() const { return static_cast<int32_t>(number()); }
    /// Writes the value into `out`; the length, or -1 for a cvar the copy does not have.
    int32_t value(char *out, int32_t cap) const {
        return cs16_cvar_get_str(name.data(), name.i32_len(), out, cap);
    }
    /// The value as the server has it now, also a protected one of this plugin's own:
    /// `read().text()`.
    live::Answer read() const { return {"cvar_value", live::Args().text(name)}; }

    /// `list()` of 5: default, description, flags, lower and upper limit (nothing for none).
    live::Answer info() const { return {"cvar_info", live::Args().text(name)}; }
    bool set_bounds(const float *min, const float *max) const {
        live::Args args;
        args.text(name);
        limit(limit(args, min), max);
        return live::Answer("cvar_set_bounds", args).ok;
    }
    /// Takes `remove` away from the flags and adds `add`.
    bool change_flags(int32_t remove, int32_t add) const {
        return live::Answer("cvar_set_flags",
                            live::Args().text(name).integer(remove).integer(add))
            .ok;
    }

    /// `func(old, new)` whenever the value is another one; the number ends the watch, 0 when
    /// there is no watch.
    int32_t on_change(void (*func)(StrView, StrView)) const {
        live::Func keep = {
            reinterpret_cast<live::AnyFunc>(func), [](live::AnyFunc f, live::Answer &args) {
                args.text();
                StrView before = args.text();
                StrView now = args.text();
                reinterpret_cast<void (*)(StrView, StrView)>(f)(before, now);
                return Reply();
            }};
        int32_t id = live::keep(keep);
        if (id == 0 || !live::Answer("cvar_on_change", live::Args().text(name).integer(id)).ok) {
            live::drop(id);
            return 0;
        }
        return id;
    }
    static bool off_change(int32_t watch) {
        return live::Answer("cvar_off_change", live::Args().integer(watch)).integer() != 0;
    }

private:
    static live::Args &limit(live::Args &args, const float *x) {
        return x ? args.number(*x) : args.none();
    }
};

/// `func(player, value)` when the client has told what `name` is set to.
inline bool query_cvar(const Player &player, StrView name, void (*func)(Player, StrView)) {
    live::Func keep = {
        reinterpret_cast<live::AnyFunc>(func), [](live::AnyFunc f, live::Answer &args) {
            Player who = live::player(args);
            args.text();
            reinterpret_cast<void (*)(Player, StrView)>(f)(who, args.text());
            return Reply();
        }};
    int32_t id = live::keep(keep);
    live::Args args;
    args.entity(player.edict_index()).text(name).integer(id);
    if (id == 0 || !live::Answer("player_query_cvar", args).ok) {
        live::drop(id);
        return false;
    }
    return true;
}

} // namespace cs16
