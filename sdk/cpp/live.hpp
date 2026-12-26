// Calls the server answers in the middle of a callback. Each topic has its own file in live/.
//
// NOT RUN YET: a compiler reads this header, live/*.hpp and crates/cs-mod-py/tests/fixtures/live_cpp.cpp
// (`cargo test -p cs-mod-sdk --test cpp_headers`), but no module was built from them. To test: build
// live_cpp.cpp with clang for WASM and run it as crates/cs-mod-py/tests/live_entities.rs does with the
// same scenario in Rust and Go.

#pragma once

#include "cs16_mod.hpp"

namespace cs16 {

namespace live {

/// The largest list of arguments in bytes.
inline constexpr size_t kArgs = 1024;
/// The largest answer that is read; what does not fit is an error.
inline constexpr size_t kAnswer = 4096;

inline void copy(void *to, const void *from, size_t n) {
    auto *out = static_cast<unsigned char *>(to);
    auto *in = static_cast<const unsigned char *>(from);
    for (size_t i = 0; i < n; ++i) {
        out[i] = in[i];
    }
}

/// Arguments: `Args().text("info_target").vec3({0, 0, 0})`.
class Args {
public:
    Args &none() { return tag(0); }
    Args &integer(int64_t x) { return tag(1).raw(&x, sizeof x); }
    Args &number(float x) { return tag(2).raw(&x, sizeof x); }
    Args &text(StrView s) {
        auto n = static_cast<uint32_t>(s.size());
        return tag(3).raw(&n, sizeof n).raw(s.data(), s.size());
    }
    Args &bytes(const uint8_t *from, uint32_t n) {
        return tag(7).raw(&n, sizeof n).raw(from, n);
    }
    /// An empty text stands for nothing.
    Args &text_or_none(StrView s) { return s.empty() ? none() : text(s); }
    Args &vec3(Vec3 v) { return tag(4).raw(&v.x, 4).raw(&v.y, 4).raw(&v.z, 4); }
    Args &entity(int64_t handle) {
        return handle == 0 ? none() : tag(6).raw(&handle, sizeof handle);
    }

    /// The next `n` values are one list.
    Args &list(uint32_t n) { return tag(5).raw(&n, sizeof n); }

    /// All of `other` behind these.
    Args &append(const Args &other) {
        fits_ = fits_ && other.fits_;
        return raw(other.bytes_, other.len_);
    }

    const unsigned char *data() const { return bytes_; }
    size_t size() const { return len_; }
    bool fits() const { return fits_; }

private:
    Args &tag(unsigned char t) { return raw(&t, 1); }
    Args &raw(const void *from, size_t n) {
        if (!fits_ || n > kArgs - len_) {
            fits_ = false;
            return *this;
        }
        copy(bytes_ + len_, from, n);
        len_ += n;
        return *this;
    }

    unsigned char bytes_[kArgs];
    size_t len_ = 0;
    bool fits_ = true;
};

/// An answer, read from front to back. When `ok` is false, `error()` says why.
class Answer {
public:
    bool ok = false;

    Answer(StrView name, const Args &args) {
        if (!args.fits()) {
            fail("the arguments are too long");
            return;
        }
        int32_t n = cs16_live_call(name.data(), name.i32_len(), args.data(),
                                   static_cast<int32_t>(args.size()));
        cs16_live_result(bytes_, static_cast<int32_t>(kAnswer));
        if (n < 0) {
            size_t end = 0;
            while (end < 255 && bytes_[end] != 0) {
                ++end;
            }
            len_ = end;
        } else if (static_cast<size_t>(n) > kAnswer) {
            fail("the answer is too long");
        } else {
            len_ = static_cast<size_t>(n);
            ok = true;
        }
    }

    /// The arguments of a function that the server calls, which are `len` bytes.
    explicit Answer(int32_t len) {
        cs16_live_result(bytes_, static_cast<int32_t>(kAnswer));
        ok = len >= 0 && static_cast<size_t>(len) <= kAnswer;
        len_ = ok ? static_cast<size_t>(len) : 0;
    }

    /// The list that comes with the event of a hook.
    static Answer event() {
        Answer answer(-1);
        int32_t n = cs16_hook_arg_bytes(answer.bytes_, static_cast<int32_t>(kAnswer));
        answer.ok = n > 0 && static_cast<size_t>(n) <= kAnswer;
        answer.len_ = answer.ok ? static_cast<size_t>(n) : 0;
        return answer;
    }

    StrView error() const {
        return ok ? StrView() : StrView(reinterpret_cast<const char *>(bytes_), len_);
    }

    int64_t integer() {
        int64_t x = 0;
        return take(1) && raw(&x, sizeof x) ? x : 0;
    }
    float number() {
        float x = 0.0f;
        return take(2) && raw(&x, sizeof x) ? x : 0.0f;
    }
    Vec3 vec3() {
        Vec3 v;
        if (take(4)) {
            raw(&v.x, 4);
            raw(&v.y, 4);
            raw(&v.z, 4);
        }
        return v;
    }
    /// Valid as long as this answer.
    StrView text() {
        uint32_t n = 0;
        if (!take(3) || !raw(&n, sizeof n) || n > len_ - at_) {
            return StrView();
        }
        StrView s(reinterpret_cast<const char *>(bytes_ + at_), n);
        at_ += n;
        return s;
    }
    /// `size` bytes, valid as long as this answer; `nullptr` when there are none.
    const uint8_t *bytes(uint32_t &size) {
        size = 0;
        uint32_t n = 0;
        if (!take(7) || !raw(&n, sizeof n) || n > len_ - at_) {
            return nullptr;
        }
        size = n;
        at_ += n;
        return bytes_ + at_ - n;
    }
    /// The number of values that follow.
    uint32_t list() {
        uint32_t n = 0;
        return take(5) && raw(&n, sizeof n) ? n : 0;
    }
    int64_t entity() {
        int64_t x = 0;
        return take(6) && raw(&x, sizeof x) ? x : 0;
    }

private:
    /// Whether a value of this kind is next; any other is left for its own reader, nothing is
    /// passed over.
    bool take(unsigned char tag) {
        if (!ok || at_ >= len_) {
            return false;
        }
        if (bytes_[at_] == tag) {
            ++at_;
            return true;
        }
        if (bytes_[at_] == 0) {
            ++at_;
        }
        return false;
    }
    bool raw(void *to, size_t n) {
        if (n > len_ - at_) {
            return false;
        }
        copy(to, bytes_ + at_, n);
        at_ += n;
        return true;
    }
    void fail(StrView why) {
        ok = false;
        len_ = why.size();
        copy(bytes_, why.data(), len_);
    }

    unsigned char bytes_[kAnswer] = {};
    size_t len_ = 0;
    size_t at_ = 0;
};

} // namespace live
} // namespace cs16

#include "live/bots.hpp"
#include "live/call.hpp"
#include "live/camera.hpp"
#include "live/clients.hpp"
#include "live/clock.hpp"
#include "live/commands.hpp"
#include "live/custom.hpp"
#include "live/control.hpp"
#include "live/cvars.hpp"
#include "live/data.hpp"
#include "live/skins.hpp"
#include "live/entities.hpp"
#include "live/acts.hpp"
#include "live/events.hpp"
#include "live/fields.hpp"
#include "live/files.hpp"
#include "live/map.hpp"
#include "live/hits.hpp"
#include "live/huds.hpp"
#include "live/items.hpp"
#include "live/looking.hpp"
#include "live/messages.hpp"
#include "live/player_class.hpp"
#include "live/modes.hpp"
#include "live/open_menu.hpp"
#include "live/plugins.hpp"
#include "live/props.hpp"
#include "live/places.hpp"
#include "live/round.hpp"
#include "live/past.hpp"
#include "live/server_info.hpp"
#include "live/shop.hpp"
#include "live/sounds.hpp"
#include "live/stats.hpp"
#include "live/tasks.hpp"
#include "live/things.hpp"
#include "live/vaults.hpp"
#include "live/view.hpp"
#include "live/voice.hpp"
#include "live/weapons.hpp"
#include "live/zones.hpp"
