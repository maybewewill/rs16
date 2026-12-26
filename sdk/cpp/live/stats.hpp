// What each player did on the map and in the round, by weapon and by opponent.

#pragma once

namespace cs16 {

struct Stats {
    bool ok = false;
    int32_t kills = 0;
    int32_t deaths = 0;
    int32_t headshots = 0;
    /// Kills of the own team.
    int32_t teamkills = 0;
    int32_t shots = 0;
    int32_t hits = 0;
    int32_t damage = 0;
    /// Hits by place: anywhere, head, chest, stomach, left arm, right arm, left leg, right leg.
    int32_t body[8] = {};
    /// The weapon asked for, or the one used last; 0 for none.
    int32_t weapon = 0;
};

namespace live {
inline Stats stats(StrView name, const Args &args) {
    Answer answer(name, args);
    Stats s;
    s.ok = answer.list() == 9;
    int32_t *parts[] = {&s.kills, &s.deaths, &s.headshots, &s.teamkills,
                        &s.shots, &s.hits,   &s.damage};
    for (int32_t *part : parts) {
        *part = static_cast<int32_t>(answer.integer());
    }
    if (answer.list() == 8) {
        for (int32_t &hits : s.body) {
            hits = static_cast<int32_t>(answer.integer());
        }
    }
    s.weapon = static_cast<int32_t>(answer.integer());
    return s;
}
} // namespace live

/// With one weapon, or with 0 all, on the map or, with `round`, since the last spawn.
inline Stats stats(Player p, int32_t weapon = 0, bool round = false) {
    live::Args args = Entity::of(p).args();
    weapon == 0 ? args.none() : args.integer(weapon);
    return live::stats("player_stats", args.integer(round));
}

/// What the player did to the other since its last spawn.
inline Stats stats_against(Player p, Player other) {
    return live::stats("player_stats_against",
                       Entity::of(p).args().entity(Entity::of(other).handle));
}

/// What the other did to the player since the player's last spawn.
inline Stats stats_from(Player p, Player other) {
    return live::stats("player_stats_from", Entity::of(p).args().entity(Entity::of(other).handle));
}

/// All numbers of the player start at 0 again, for every plugin but those of AMXX.
inline live::Answer reset_stats(Player p) { return {"player_stats_reset", Entity::of(p).args()}; }

} // namespace cs16
