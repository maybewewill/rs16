// The classes in C++, as in `classes_rs` and `classes_go`. Only its syntax is checked, by
// `cargo test -p cs-mod-sdk --test cpp_headers`.

#include "live.hpp"

using namespace cs16;

namespace {

const PlayerData own;
const PlayerData bank{"bank"};
const Skins skins{"/skins"};
int runs = 0;

void tasks() {
    Scheduler().every(0.1f, 3, [] { ++runs; });
    Scheduler().next_frame([] {});
    Task bomb = Scheduler{.name = "bomb"}.after(9.0f, [] {});
    if (bomb && bomb.exists() && bomb.left() > 1.0f) {
        bomb.change(1.0f);
        Task::named("bomb").cancel();
    }
    Scheduler().after(Player(0), 1.0f, [](Player player) {
        own.set(player, "points", 5);
        own.set(player, "skin", "pirate");
        bank.set(player, "share", 0.5f);
        if (own.add(player, "points", 10) == 15 && own.get(player, "skin").text() == "pirate" &&
            bank.number(player, "share") > 0.0f && own.saved(player)) {
            ++runs;
        }
    });
}

void open_skins() {
    skins.open("Skins");
    skins.add({.name = "Arctic", .model = "arctic", .team = "t"});
    skins.add({.name = "Gold", .weapon = "ak47", .view = "models/v_gold.mdl"});
    if (skins.chosen(Player(0)).text().empty() && skins.choose(Player(0), "Gold", "ak47")) {
        skins.show(Player(0));
    }
}

} // namespace

CS16_ON_HOOK(HookId::RoundStart, HookPhase::Post, on_round) {
    own.open(live::Args().text("points").integer(0).text("skin").text("none"));
    bank.open(live::Args().text("share").number(0.25f));
    tasks();
    open_skins();
    return HookAction::Continue;
}

CS16_EXPORT_PLUGIN()
