// The scenario of `live_past.rs` in C++. There is no C++ compiler for WASM in the tests, so only its
// syntax is checked, by `cargo test -p cs-mod-sdk --test cpp_headers`.

#include "live.hpp"

using cs16::Player;
using cs16::Rewind;

namespace {

bool scenario(Player bot, Player other) {
    bool fine = !Rewind::watch(bot, other, 1.0f, 1.0f) && Rewind::watching(bot) == 0.0f;
    fine = fine && !Rewind::unwatch(bot) && Rewind::kept() > 2.0f;
    fine = fine && Rewind::back(1.0f, 4.0f) >= 1.0f && Rewind::left() > 0.0f;
    return fine && Rewind::stop() && !Rewind::keep(-1.0f);
}

} // namespace

CS16_ON_HOOK(cs16::HookId::RoundStart, cs16::HookPhase::Post, on_round) {
    return scenario(Player{0}, Player{1}) ? cs16::HookAction::Continue : cs16::HookAction::Handled;
}

CS16_EXPORT_PLUGIN()
