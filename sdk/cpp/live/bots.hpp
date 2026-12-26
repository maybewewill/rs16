// Orders for bots. Under every order a bot still shoots at the enemies it sees. An order ends with
// `bot_free`, with the bot's death, with the round, and when the player it is about is dead or gone.
// False: the bot cannot, for it is dead or no way leads there.

#pragma once

namespace cs16 {

namespace live {
inline Args about(Player bot) {
    Args args;
    return args.entity(bot.edict_index());
}
} // namespace live

/// Goes there and stays.
inline bool bot_go(Player bot, Vec3 pos) {
    return live::Answer("bot_go", live::about(bot).vec3(pos)).integer() != 0;
}

/// Watches from there; no noise lures it away.
inline bool bot_hold(Player bot, Vec3 pos) {
    return live::Answer("bot_hold", live::about(bot).vec3(pos)).integer() != 0;
}

/// Watches from where it is.
inline bool bot_hold(Player bot) {
    return live::Answer("bot_hold", live::about(bot)).integer() != 0;
}

/// Goes after this player of the other team until they are dead.
inline bool bot_attack(Player bot, Player target) {
    return live::Answer("bot_attack", live::about(bot).entity(target.edict_index())).integer() != 0;
}

inline bool bot_follow(Player bot, Player leader) {
    return live::Answer("bot_follow", live::about(bot).entity(leader.edict_index())).integer() != 0;
}

/// The bot thinks for itself again; whether it had an order.
inline bool bot_free(Player bot) {
    return live::Answer("bot_free", live::about(bot)).integer() != 0;
}

/// Buys by the name of a buy command ("ak47", "vesthelm", "hegren"), with the bot's money and in its
/// buy zone, and the bot buys nothing itself this round. Whether it paid.
inline bool bot_buy(Player bot, StrView item) {
    return live::Answer("bot_buy", live::about(bot).text(item)).integer() != 0;
}

/// What the bot is doing, in one word (the guide has them all): `bot_task(bot).text()`; empty for a
/// human.
inline live::Answer bot_task(Player bot) {
    return live::Answer("bot_task", live::about(bot));
}

} // namespace cs16
