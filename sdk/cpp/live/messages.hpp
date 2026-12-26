// Messages to the clients.
//
// The hook is HookId::UserMessage with the name of the message in cs16_hook_arg_str(0) and the slot
// of its player, or -1, in cs16_hook_arg_i32(0). `message_only` keeps the other messages away.

#pragma once

namespace cs16 {

/// A message of the game or, as temp_entity, weapon_anim, room_type and intermission, of the engine.
/// The server refuses what the original client could not read.
///
///     Message("ScreenFade").values({4096, 1024, 0, 255, 0, 0, 120}).to(player).send();
class Message {
public:
    /// To everybody, if no receiver follows.
    explicit Message(StrView name) : name_(name) {}

    Message &value(int32_t x) { return values_.integer(x), one(); }
    Message &value(float x) { return values_.number(x), one(); }
    /// A text, or the name of a precached model for its number.
    Message &value(StrView x) { return values_.text(x), one(); }
    Message &value(const char *x) { return value(StrView(x)); }
    /// Three coordinates.
    Message &value(Vec3 x) { return values_.vec3(x), one(); }
    Message &value(Entity x) { return values_.entity(x.handle), one(); }
    template <size_t N>
    Message &values(const int32_t (&all)[N]) {
        for (int32_t x : all) {
            value(x);
        }
        return *this;
    }

    Message &to(Player player) { return to_ = live::Args().entity(player.edict_index()), *this; }
    /// To everybody who can see this place, or hear something from it.
    Message &near(Vec3 place, bool heard = false) {
        heard_ = heard;
        return to_ = live::Args().vec3(place), *this;
    }
    /// It may get lost: for effects that nobody misses.
    Message &unreliable() { return reliable_ = false, *this; }
    /// Other plugins hear of it as if the game had sent it.
    Message &with_hooks() { return hooks_ = true, *this; }

    live::Answer send() const {
        live::Args args;
        args.text(name_).list(count_).append(values_).append(to_);
        return {"message_send", args.integer(reliable_).integer(heard_).integer(hooks_)};
    }

private:
    Message &one() { return ++count_, *this; }

    StrView name_;
    live::Args values_;
    live::Args to_ = live::Args().none();
    uint32_t count_ = 0;
    bool reliable_ = true;
    bool heard_ = false;
    bool hooks_ = false;
};

/// The hook of this plugin is for this message, and for others named the same way. While the plugin
/// is loaded.
inline live::Answer message_only(StrView name) {
    return {"message_only", live::Args().text(name)};
}

/// The values of the message, in the hook: `list()`, then one after another.
inline live::Answer message_values() { return {"message_args", live::Args()}; }

/// Changes a value of the message, in the hook before it is sent.
inline live::Answer set_message_value(int32_t index, int32_t x) {
    return {"message_set", live::Args().integer(index).integer(x)};
}
inline live::Answer set_message_value(int32_t index, float x) {
    return {"message_set", live::Args().integer(index).number(x)};
}
inline live::Answer set_message_value(int32_t index, StrView x) {
    return {"message_set", live::Args().integer(index).text(x)};
}

} // namespace cs16
