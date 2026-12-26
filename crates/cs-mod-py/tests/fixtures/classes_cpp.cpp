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
    skins.open("Skins", {}, "points");
    skins.add({.name = "Arctic", .model = "arctic", .team = "t"});
    skins.add({.name = "Gold", .weapon = "ak47", .view = "models/v_gold.mdl", .price = 500});
    if (skins.give(Player(0), "Gold", "ak47") && !skins.owns(Player(0), "Gold", "ak47")) {
        skins.take(Player(0), "Gold", "ak47");
    }
    if (skins.chosen(Player(0)).text().empty() && skins.choose(Player(0), "Gold", "ak47")) {
        skins.show(Player(0));
    }
}

const Zone zone{"home"};
const Hud hello{.name = "hello", .y = 0.1f, .color = {0, 255, 0}, .effect = "type"};

void zones() {
    zone.on_enter([](Player player) { hello.show(player, "hello", 5.0f); });
    zone.on_leave([](Player player) {
        if (zone.time() > 1.0) {
            hello.clear(player);
        }
    });
    zone.on_inside(1.0f, [](Player player) { zone.show(player); });
    int64_t ring = zone.add_round({0, 0, 0}, 1000.0f);
    if (zone.resize(ring, 10.0f, 60.0f, {5, 5, 5}) && zone.has(Player(0))) {
        zone.remove(zone.add({0, 0, 0}, {1, 1, 1}));
        zone.resize(ring, 10.0f, 60.0f);
        hello.show_all("bye");
        hello.clear_all();
    }
}

const Prop crate{.model = "models/w_c4.mdl", .solid = true, .animation = "idle"};

void props() {
    crate.open();
    crate.on_touch([](Player player, Entity entity) { hello.show(player, "touch"); entity.remove(); });
    crate.on_use([](Player, Entity entity) { crate.animate(entity, "open"); });
    crate.on_arrive([](Entity entity) { crate.stop(entity); });
    Entity one = crate.add({0, 0, 64}, 90.0f);
    crate.move(one, {{100, 0, 64}, {100, 100, 64}}, 5.0f, true);
    crate.all([](Entity entity) { entity.valid(); });
    crate.clear();
}

const PlayerClass zombie{.name = "Zombie", .health = 1500, .model = "zombie", .only_knife = true, .voice = 50};
const Shop shop{"/shop"};
const Shop dear{"/dear"};

void shops() {
    zombie.open();
    zombie.on_begin([](Player player) { hello.show(player, "brains"); });
    zombie.ability("Leap", "use", 5.0f, [](Player player) { return Reply(leap(player)); });
    shop.open("Shop");
    shop.item({.name = "Zombie", .price = 100, .per_round = 1}, [](Player player) {
        return Reply(!zombie.has(player) && zombie.give(player));
    });
    dear.open("Dear", "", "points", true);
    dear.item({.name = "Cure", .player_class = "Zombie"}, [](Player player) {
        return zombie.take(player) ? Reply() : Reply("you are fine");
    });
    dear.show(Player(0));
    dear.buy(Player(0), "Cure");
}

const GameMode mode{.name = "Infection", .time_wins = "humans", .respawn = 3, .infect = true};

void modes() {
    mode.open();
    mode.side({.name = "humans", .team = "ct"});
    mode.side({.name = "zombies", .player_class = "Zombie", .team = "t", .first = 1});
    mode.on_round([] { hello.show_all("a new round"); });
    mode.on_countdown([](int32_t left) { runs = left; });
    mode.on_begin([] { mode.put(Player(0), "zombies"); });
    mode.on_infect([](Player, Player by) { hello.show(by, "more"); });
    mode.on_end([](StrView side) { mode.win(side.empty() ? StrView("humans") : side); });
    if (mode.start() && mode.running() && mode.side_of(Player(0)).text().empty()) {
        mode.stop();
    }
}

const Camera eye{"eye"};

void camera() {
    eye.open();
    eye.on_end([](Player player) { eye.fly(player, {{0, 0, 9}, {9, 0, 9}}, 5.0f, true); });
    if (!eye.stop(Player(0))) {
        eye.fly(Player(0), {{0, 0, 9}}, 5.0f, Vec3{1, 2, 3});
    }
}

} // namespace

CS16_ON_HOOK(HookId::RoundStart, HookPhase::Post, on_round) {
    own.open(live::Args().text("points").integer(0).text("skin").text("none"));
    bank.open(live::Args().text("share").number(0.25f));
    tasks();
    open_skins();
    zones();
    props();
    shops();
    modes();
    camera();
    return HookAction::Continue;
}

CS16_EXPORT_PLUGIN()
