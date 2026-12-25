// Functions of the plugin that the server calls back: what a live call gets where the guide says
// `func`.

#pragma once

namespace cs16 {

/// What a function can give back to the server: nothing, yes, no, or the reason for a no, which
/// the player gets to read.
struct Reply {
    int32_t code = 0;

    Reply() = default;
    Reply(bool yes) : code(yes ? 1 : 2) {}
    Reply(const char *why) : code(3) {
        StrView text(why);
        cs16_hook_set_override_str(text.data(), text.i32_len());
    }
};

namespace live {

/// Any function of the plugin, and the one that knows its arguments.
using AnyFunc = void (*)();
struct Func {
    AnyFunc func = nullptr;
    Reply (*call)(AnyFunc, Answer &) = nullptr;
};

/// How many functions may wait at the same time.
inline constexpr int32_t kFuncs = 256;
inline Func g_funcs[kFuncs];

/// The number under which the server calls `func`, 0 when there is no place.
inline int32_t keep(Func func) {
    for (int32_t i = 0; i < kFuncs; ++i) {
        if (g_funcs[i].call == nullptr) {
            g_funcs[i] = func;
            return i + 1;
        }
    }
    return 0;
}

inline void drop(int32_t id) {
    if (id > 0 && id <= kFuncs) {
        g_funcs[id - 1] = Func();
    }
}

inline Player player(Answer &args) { return Player(static_cast<int32_t>(args.entity()) - 1); }

inline Func plain(void (*func)()) {
    return {func, [](AnyFunc f, Answer &) {
                f();
                return Reply();
            }};
}

inline Func for_player(void (*func)(Player)) {
    return {reinterpret_cast<AnyFunc>(func), [](AnyFunc f, Answer &args) {
                reinterpret_cast<void (*)(Player)>(f)(player(args));
                return Reply();
            }};
}

} // namespace live
} // namespace cs16

// The server calls it, nothing in the plugin does: the compiler must keep it all the same.
#if defined(__wasm__) || defined(__wasm32__)
#define CS16_KEPT __attribute__((used))
#else
#define CS16_KEPT
#endif

extern "C" CS16_EXPORT CS16_KEPT inline int32_t cs_mod_call(int32_t id, int32_t flags, int32_t len) {
    if (id <= 0 || id > cs16::live::kFuncs) {
        return 0;
    }
    cs16::live::Func func = cs16::live::g_funcs[id - 1];
    // 1: this was the last call, 2: only forget the function.
    if (flags != 0) {
        cs16::live::drop(id);
    }
    if (func.call == nullptr || (flags & 2) != 0) {
        return 0;
    }
    cs16::live::Answer args(len);
    return func.call(func.func, args).code;
}
