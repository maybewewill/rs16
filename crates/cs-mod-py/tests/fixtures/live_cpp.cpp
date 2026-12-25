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

    e.remove();
    auto gone = e.set("netname", "ghost");
    return same && near == 1 && all > 0 && hit && miss && box && !e.valid() && !gone.ok &&
           !gone.error().empty();
}

} // namespace

CS16_ON_HOOK(cs16::HookId::RoundStart, cs16::HookPhase::Post, on_round) {
    return scenario() ? cs16::HookAction::Continue : cs16::HookAction::Handled;
}

CS16_EXPORT_PLUGIN()
