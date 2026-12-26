// The scenario of `live_control.rs` in C++. There is no C++ compiler for WASM in the tests, so only
// its syntax is checked, by `cargo test -p cs-mod-sdk --test cpp_headers`.

#include "live.hpp"

using cs16::Player;

namespace {

bool scenario(Player bot, int64_t other) {
    bool ok = cs16::take_buttons(bot, 33);
    cs16::TakenButtons taken = cs16::taken_buttons(bot);
    ok = ok && taken.held == 0 && taken.pressed == 0 && cs16::take_buttons(bot, 0);
    return ok && cs16::set_sees(bot, other, false) && !cs16::sees(bot, other) &&
           cs16::set_sees(bot, other, true);
}

} // namespace

CS16_ON_HOOK(cs16::HookId::RoundStart, cs16::HookPhase::Post, on_round) {
    return scenario(Player{0}, 2) ? cs16::HookAction::Continue : cs16::HookAction::Handled;
}

CS16_EXPORT_PLUGIN()
