// Values with a name that know how old they are.

#pragma once

namespace cs16 {

/// A vault, by its name. It is there from the first use on, for all plugins, those of AMXX too
/// (`nvault`), and outlives the server.
struct Vault {
    StrView name;

    /// `text()`, empty if there is no such value.
    live::Answer get(StrView key) const { return {"vault_get", with(key)}; }

    /// Writes a value with the time of now.
    live::Answer set(StrView key, StrView value) const {
        return {"vault_set", with(key).text(value)};
    }

    /// Writes a value that has no time: `prune` leaves it.
    live::Answer keep(StrView key, StrView value) const {
        return {"vault_set", with(key).text(value).integer(1)};
    }

    /// `integer()` is 1 if it was there.
    live::Answer remove(StrView key) const { return {"vault_remove", with(key)}; }

    /// `list()`, then as many `text()`.
    live::Answer keys() const { return {"vault_keys", live::Args().text(name)}; }

    /// When the value was written, in seconds since 1970, and 0 if it has no time: `integer()`.
    live::Answer written(StrView key) const { return {"vault_written", with(key)}; }

    /// Gives a value the time of now: `integer()` is 1 if it is there.
    live::Answer touch(StrView key) const { return {"vault_touch", with(key)}; }

    /// Removes the values written before a time, in seconds since 1970: `integer()` is how many.
    live::Answer prune(int64_t before) const {
        return {"vault_prune", live::Args().text(name).integer(before)};
    }

private:
    live::Args with(StrView key) const { return live::Args().text(name).text(key); }
};

} // namespace cs16
