// Which parts of whom the shots of a player may hit. The rules of an attacker end when they leave.

#pragma once

namespace cs16 {

enum HitPart : uint8_t {
    kHitRest = 1 << 0,
    kHitHead = 1 << 1,
    kHitChest = 1 << 2,
    kHitStomach = 1 << 3,
    kHitLeftArm = 1 << 4,
    kHitRightArm = 1 << 5,
    kHitLeftLeg = 1 << 6,
    kHitRightLeg = 1 << 7,
    kHitAll = 255,
};

/// `parts` is a sum of the numbers above. Without a player (`nullptr`) it goes for every
/// player who is there now, not for those who join later. A shot that meets a closed part ends there.
inline live::Answer let_hit(uint8_t parts, const Player *attacker = nullptr,
                            const Player *target = nullptr) {
    live::Args args;
    uint32_t count = 0;
    for (int part = 0; part < 8; part++) count += parts >> part & 1;
    args.list(count);
    for (int part = 0; part < 8; part++)
        if (parts >> part & 1) args.integer(part);
    const Player *players[] = {attacker, target};
    for (const Player *player : players)
        if (player)
            args.entity(player->edict_index());
        else
            args.none();
    return {"hits_let", args};
}

/// The parts of `target` that shots of `attacker` hit: `list()` is how many there are, each an
/// `integer()` from 0 (the rest) to 7 (the right leg).
inline live::Answer can_hit(Player attacker, Player target) {
    live::Args args;
    args.entity(attacker.edict_index()).entity(target.edict_index());
    return {"hits_allowed", args};
}

} // namespace cs16
