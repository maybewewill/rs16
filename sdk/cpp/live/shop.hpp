// A menu of things with prices.

#pragma once

namespace cs16 {

/// Something to buy: `{.name = "100 health", .price = 1000}`.
struct Item {
    StrView name;
    int64_t price = 0;
    /// How often one player can buy it in a round and on a map; 0 is without a limit.
    int64_t per_round = 0;
    int64_t per_map = 0;
    /// "t" or "ct".
    StrView team = {};
    /// Letters of admin flags.
    StrView access = {};
    /// The name of a PlayerClass of this plugin.
    StrView player_class = {};
};

/// A shop by the command that opens it in the chat.
///
///     static const Shop shop{"/shop"};
///     // While the plugin is loaded:
///     shop.open("Shop");
///     shop.item({.name = "100 health", .price = 1000}, [](Player player) {
///         player.set_health(100);
///         return Reply();
///     });
struct Shop {
    StrView command;

    /// Players pay with the money of the game. `dead`: the dead may buy, too.
    bool open(StrView title, bool dead = false) const {
        return live::Answer("shop_open",
                            live::Args().text(title).text(command).none().integer(dead))
            .ok;
    }
    /// Players pay with a whole number in PlayerData, which has to be open already; `data` is its
    /// name, empty for the plugin's own.
    bool open(StrView title, StrView data, StrView field, bool dead = false) const {
        live::Args all;
        all.text(title).text(command).list(2).text_or_none(data).text(field);
        return live::Answer("shop_open", all.integer(dead)).ok;
    }

    /// `func` hands it out. `false` or a text for the player gives the price back.
    bool item(const Item &item, Reply (*func)(Player)) const {
        int32_t id = live::keep(
            {reinterpret_cast<live::AnyFunc>(func), [](live::AnyFunc f, live::Answer &args) {
                 return reinterpret_cast<Reply (*)(Player)>(f)(live::player(args));
             }});
        live::Args all;
        all.text(command).text(item.name).integer(item.price).integer(id);
        all.integer(item.per_round).integer(item.per_map);
        all.text_or_none(item.team).text_or_none(item.access);
        all.text_or_none(item.player_class);
        bool ok = id != 0 && live::Answer("shop_item", all).ok;
        if (!ok) {
            live::drop(id);
        }
        return ok;
    }

    bool show(Player player) const {
        live::Args all;
        return live::Answer("shop_show", all.text(command).entity(player.edict_index())).ok;
    }
    /// As if the player had chosen it in the menu, with the next frame.
    bool buy(Player player, StrView name) const {
        live::Args all;
        all.text(command).entity(player.edict_index()).text(name);
        return live::Answer("shop_buy", all).ok;
    }
};

} // namespace cs16
