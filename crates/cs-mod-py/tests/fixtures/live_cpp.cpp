// The scenario of `live_entities.rs` in C++. There is no C++ compiler for WASM in the tests, so only
// its syntax is checked, by `cargo test -p cs-mod-sdk --test cpp_headers`.

#include "live.hpp"

using cs16::Entity;
using cs16::Ignore;
using cs16::Vec3;

namespace {

bool scenario() {
    Entity e = Entity::create("info_target");
    if (!e || !e.set("origin", Vec3{100, 0, 500}).ok || !e.set("netname", "crate").ok) {
        return false;
    }
    e.set("iuser2", -7);
    e.set("gravity", 0.5f);
    e.set("euser1", e);
    e.set("solid", 2);
    e.set_size(Vec3{-8, -8, -8}, Vec3{8, 8, 8});
    e.key_value("targetname", "crate");
    bool same = e.get("origin").vec3().x == 100.0f && e.get("netname").text() == "crate" &&
                e.get("iuser2").integer() == -7 && Entity{e.get("euser1").entity()} == e;

    int32_t near = 0;
    cs16::entities_in_sphere(Vec3{90, 0, 500}, 50.0f, "info_target", [&](Entity) { ++near; });
    int32_t all = 0;
    cs16::entities_by_class("info_target", [&](Entity) { ++all; });

    Vec3 start{0, 0, 500};
    Vec3 end{200, 0, 500};
    bool hit = cs16::trace_line(start, end).entity == e;
    bool miss = !cs16::trace_line(start, end, Ignore::Nothing, e).entity;
    bool box = cs16::trace_hull(start, end, 1).fraction < 1.0f;

    cs16::Line lines[2] = {{start, end}, {end, start}};
    int32_t hits = 0;
    cs16::trace_lines(lines, 2, Ignore::Nothing, {},
                      [&](uint32_t, const cs16::Trace &t) { hits += t.entity == e; });
    box = box && hits == 2;
    cs16::StrView fields[] = {"velocity", "iuser2"};
    box = box && cs16::set_entities(fields, 1, [&](uint32_t, cs16::live::Args &row) {
        row.entity(e.handle).vec3(Vec3{1, 2, 3}).integer(5);
    });

    int32_t shops = 0;
    cs16::Place gate;
    gate.kind = "box";
    gate.name = "gate";
    gate.max = {8.0f, 8.0f, 64.0f};
    gate.id = cs16::add_place(gate);
    if (cs16::note_place(gate.id, "opens at noon") && cs16::change_place(gate) &&
        cs16::unsaved_places() && cs16::places_revision() > 0 && cs16::save_places().ok) {
        cs16::remove_place(gate.id);
    }
    cs16::places_near("shop", {0.0f, 0.0f, 0.0f}, 1, 0.0f, [&](const cs16::Place &p) {
        cs16::place_by_id(p.id, [&](const cs16::Place &) { ++shops; });
    });
    cs16::place_in_view(cs16::Player(0), [&](const cs16::Place &) { ++shops; });
    cs16::places("shop", [&](const cs16::Place &p) {
        if (p.kind == "box" && p.at.x < p.max.x) {
            ++shops;
        }
    });

    e.remove();
    auto gone = e.set("netname", "ghost");
    return shops == 0 && same && near == 1 && all > 0 && hit && miss && box && !e.valid() && !gone.ok &&
           !gone.error().empty();
}

bool fields() {
    return cs16::field("fov").number() > 0 && cs16::set_field("viewmodel", "models/v_ak47.mdl").ok &&
           cs16::set_field("fov", 55.0f).ok && cs16::set_field("origin", Vec3{0, 0, 0}).ok &&
           cs16::set_field("iuser1", 4).ok;
}

bool views() {
    cs16::Player p(0);
    return cs16::set_camera(p, "behind").integer() == 1 && cs16::view_entity(p).entity() > 32 &&
           cs16::attach_view(p, cs16::Entity{40}).ok && cs16::reset_view(p).ok &&
           cs16::view_angles(p).ok && cs16::look_dir(p).ok;
}

bool voices() {
    cs16::Player p(0);
    return cs16::set_voice(p, cs16::kVoiceMuted).ok && cs16::voice(p).integer() == 1 &&
           cs16::let_hear(p, p, true).ok && cs16::hear_by_rules(p, p).ok;
}

bool server() {
    return cs16::set_server_info("a", "b").ok && cs16::server_info("a").text() == "b" &&
           cs16::set_local_info("a", "b").ok && cs16::local_info("a").text() == "b" &&
           cs16::is_map_valid("de_dust2").integer() == 1 && cs16::is_dedicated_server().ok &&
           cs16::set_game_name("Own game").ok && cs16::game_name().text() == "Own game" &&
           cs16::on_pause([] {}) && cs16::on_unpause([] {});
}

bool menus() {
    cs16::Player p(0);
    auto open = cs16::open_menu(p);
    bool good = open.ok && (open.list() != 3 || (open.text().empty() && open.text() == "radio1"));
    return good && open.integer() == 0 && cs16::close_menu(p).ok;
}

bool hits() {
    cs16::Player p(0);
    if (!cs16::let_hit(cs16::kHitHead | cs16::kHitChest, &p, &p).ok) return false;
    auto open = cs16::can_hit(p, p);
    if (open.list() != 2 || open.integer() != 1 || open.integer() != 2) return false;
    return cs16::let_hit(cs16::kHitAll).ok;
}

bool plugins() {
    cs16::PluginInfo plugin;
    int32_t running = 0;
    for (int32_t at = 0;; at++) {
        auto answer = cs16::plugin_at(at);
        if (!cs16::read_plugin(answer, plugin)) return running > 0 && at > 0;
        if (plugin.status == "running") running++;
        for (uint32_t i = 0; i < plugin.cvars; i++)
            if (answer.text().empty()) return false;
    }
}

bool items() {
    cs16::ItemInfo ak, vest;
    auto first = cs16::item("cv47");
    auto second = cs16::item(31);
    auto none = cs16::item(2);
    return cs16::read_item(first, ak) && ak.id == 28 && ak.kind == "rifle" &&
           cs16::read_item(second, vest) && vest.alias == "vest" && !cs16::read_item(none, vest);
}

bool things(cs16::Entity rack, cs16::Entity hostage) {
    cs16::HostageInfo info;
    if (cs16::hostage(rack, info) || !cs16::set_hostage_leader(hostage, rack).ok) return false;
    if (!cs16::hostage(hostage, info) || !(info.leader == rack)) return false;
    if (!cs16::set_hostage_next_use(hostage, info.last_use + 1).ok) return false;
    if (!cs16::set_hostage_last_use(hostage, 1).ok) return false;
    if (!cs16::set_armoury(rack, 28, 5).ok) return false;
    auto of = cs16::armoury(rack);
    if (of.list() != 2 || of.integer() != 28 || of.integer() != 5) return false;
    return !cs16::box_weapon(rack).ok && cs16::give_knives(true).ok &&
           cs16::knives_given().integer() == 1;
}

bool more() {
    auto rack = cs16::Entity::create("armoury_entity");
    auto hostage = cs16::Entity::create("hostage_entity");
    return things(rack, hostage);
}

bool sounds() {
    cs16::Sound sound("own/a.wav");
    sound.channel(3).volume(0.5f).attenuation(2.0f).pitch(140);
    return sound.emit(cs16::Player(0)).ok && sound.emit(cs16::Entity{1}).ok;
}

bool messages() {
    cs16::Player p(0);
    bool sent = cs16::Message("ScreenFade").values({4096, 1024, 0, 255, 0, 0, 120}).to(p).send().ok;
    cs16::Message light("temp_entity");
    light.value(27).value(Vec3{0, 0, 0}).values({20, 255, 0, 0, 50, 10}).near(Vec3{0, 0, 0});
    sent = sent && light.unreliable().send().ok;
    auto icon = cs16::Message("StatusIcon").value(1).value("dmg_cold").with_hooks().send();
    cs16::set_lights("b");
    cs16::reset_lights();
    return sent && icon.ok && cs16::message_only("StatusIcon").ok;
}

bool clocks() {
    cs16::Moment now = cs16::now();
    bool good = now.ok && now.year > 2001 && cs16::local_time(now.time).day == now.day;
    good = good && cs16::format_time("%Y", now.time).text().size() == 4;
    good = good && cs16::parse_time("2001-09-09", "%Y-%m-%d").integer() > 0;
    cs16::Vault bank{"bank"};
    good = good && bank.set("a", "1600").ok && bank.keep("vip", "yes").ok;
    good = good && bank.get("a").text() == "1600" && bank.written("vip").integer() == 0;
    good = good && bank.touch("a").integer() == 1 && bank.prune(now.time).integer() >= 0;
    good = good && bank.keys().list() > 0 && bank.remove("vip").integer() == 1;
    cs16::Player a(0), b(1);
    cs16::Stats all = cs16::stats(a), rifle = cs16::stats(a, 28, true);
    good = good && all.ok && rifle.weapon == 28 && all.body[1] >= 0;
    good = good && cs16::stats_against(a, b).kills == cs16::stats_from(b, a).kills;
    return good && cs16::reset_stats(a).ok;
}

bool files() {
    cs16::write_file("logs/day.txt", "one\n");
    cs16::write_file("logs/day.txt", "two\n", true);
    auto text = cs16::read_file("logs/day.txt");
    bool good = text.ok && text.text() == "one\ntwo\n" && cs16::read_file("a.txt", 4000).ok;
    auto names = cs16::list_files("logs");
    good = good && names.list() == 1 && names.text() == "day.txt" && cs16::list_files().ok;
    good = good && cs16::list_files("logs", 1).list() == 0;
    auto info = cs16::file_info("logs/day.txt");
    good = good && info.list() == 2 && info.integer() == 8 && info.integer() > 0;
    good = good && cs16::rename_file("logs/day.txt", "old.txt").integer() == 1;
    good = good && cs16::read_game_file("mapcycle.txt").ok && cs16::list_game_files("maps").ok;
    good = good && cs16::game_file_info("maps/de_dust2.nav").ok;
    good = good && cs16::hash("abc", "md5").text() == "900150983cd24fb0d6963f7d28e17f72";
    const uint8_t two[] = {255, 0};
    good = good && cs16::write_bytes("own.dat", two, 2).ok;
    auto back = cs16::read_bytes("own.dat");
    uint32_t size = 0;
    const uint8_t *bytes = back.bytes(size);
    good = good && size == 2 && bytes[0] == 255 && cs16::read_game_bytes("mapcycle.txt").ok;
    good = good && cs16::hash_file("old.txt").ok && cs16::hash_game_file("mapcycle.txt").ok;
    return good && cs16::delete_file("logs").integer() == 1 && cs16::log_event("a line").ok;
}

bool acts() {
    cs16::Entity e{1}, other{2};
    cs16::damage(e, 10.0f, other);
    cs16::radius_damage(Vec3{0, 0, 0}, 100.0f, 200.0f, other);
    cs16::use(e);
    cs16::use(e, other, cs16::UseType::On, 1.0f);
    cs16::touch(e, other);
    cs16::think(e);
    cs16::play(e, "walk");
    cs16::play(e, 1, 0.5f);
    auto sequence = cs16::find_sequence(e, "walk");
    bool walks = sequence.list() == 4 && sequence.integer() == 1 && sequence.number() > 0.0f;
    auto box = cs16::model_box(e, 1);
    walks = walks && box.list() == 2 && box.vec3().x < 0.0f;
    walks = walks && cs16::set_controller(e, 0, 45.0f).number() > 0.0f;
    walks = walks && cs16::walk(e, 90.0f, 8.0f).integer() == 1;
    return walks && cs16::drop_to_floor(e).ok && cs16::can_see(e, other).ok &&
           cs16::in_view_cone(e, Vec3{1, 2, 3}, true).ok;
}

} // namespace

CS16_ON_HOOK(cs16::HookId::LogEvent, cs16::HookPhase::Post, on_log) {
    auto parts = cs16::log_parts();
    bool start = parts.list() == 2 && !parts.text().empty() && parts.text() == "Round_Start";
    return start && cs16::class_only("think", "lamp").ok ? cs16::HookAction::Handled
                                                         : cs16::HookAction::Continue;
}

CS16_ON_HOOK(cs16::HookId::MapKeyValues, cs16::HookPhase::Pre, on_map_keys) {
    auto keys = cs16::map_keys();
    if (keys.list() > 2 && keys.text() == "classname") {
        cs16::set_map_key("targetname", "first");
        cs16::remove_map_key("gravity");
    }
    return cs16::HookAction::Continue;
}

CS16_ON_HOOK(cs16::HookId::UserMessage, cs16::HookPhase::Pre, on_message) {
    auto values = cs16::message_values();
    if (values.list() == 5 && values.integer() == 1 && values.text() == "dmg_cold") {
        cs16::set_message_value(1, "dmg_heat");
        cs16::set_message_value(0, 2);
    }
    return cs16::HookAction::Continue;
}

CS16_ON_HOOK(cs16::HookId::RoundStart, cs16::HookPhase::Post, on_round) {
    return scenario() && clocks() && files() && acts() && messages() && sounds() && fields() && views() && voices() && server() && menus() && hits() && plugins() && items() && more() ? cs16::HookAction::Continue : cs16::HookAction::Handled;
}

CS16_EXPORT_PLUGIN()
