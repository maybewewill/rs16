// What a hook is about, field by field: in RunUsercmd the command of the player, in
// UpdateClientData what a client is told of its own player, in AddToFullPack what it is told of an
// entity. The guide has the names.
//
// The command can be changed in the hook before, the others in the hook after. The server refuses
// what the original client could not draw.

#pragma once

namespace cs16 {

/// `field("fov").number()`, `field("origin").vec3()` and so on.
inline live::Answer field(StrView name) { return {"field_get", live::Args().text(name)}; }

inline live::Answer set_field(StrView name, int32_t x) {
    return {"field_set", live::Args().text(name).integer(x)};
}
inline live::Answer set_field(StrView name, float x) {
    return {"field_set", live::Args().text(name).number(x)};
}
inline live::Answer set_field(StrView name, Vec3 x) {
    return {"field_set", live::Args().text(name).vec3(x)};
}
/// A model can be given by its name.
inline live::Answer set_field(StrView name, StrView x) {
    return {"field_set", live::Args().text(name).text(x)};
}

} // namespace cs16
