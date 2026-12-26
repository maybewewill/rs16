// The scenario of `live_bots.rs` in C++. There is no C++ compiler for WASM in the tests, so only its
// syntax is checked, by `cargo test -p cs-mod-sdk --test cpp_headers`.

#include "live.hpp"

using cs16::Player;
using cs16::Vec3;

namespace {

bool scenario(Player bot, Player other) {
    Vec3 home{0, 0, 64};
    bool taken = cs16::bot_go(bot, home) && cs16::bot_task(bot).text() == "go";
    taken = taken && cs16::bot_hold(bot) && cs16::bot_hold(bot, home);
    taken = taken && cs16::bot_attack(bot, other) && cs16::bot_follow(bot, other);
    return taken && cs16::bot_free(bot) && !cs16::bot_free(bot) && !cs16::bot_buy(bot, "a car");
}

} // namespace

CS16_ON_HOOK(cs16::HookId::RoundStart, cs16::HookPhase::Post, on_round) {
    return scenario(Player{0}, Player{1}) ? cs16::HookAction::Continue : cs16::HookAction::Handled;
}

CS16_EXPORT_PLUGIN()
