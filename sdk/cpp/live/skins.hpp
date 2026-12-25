// Models for players and weapons, chosen in a menu.

#pragma once

namespace cs16 {

/// One skin: a player model, or models for a weapon. What is empty is as usual.
struct Skin {
    StrView name;
    /// The folder in `models/player`.
    StrView model = {};
    /// `ak47`
    StrView weapon = {};
    /// The weapon as the player sees it, as the others see it, and on the ground.
    StrView view = {};
    StrView hand = {};
    StrView world = {};
    /// `t`, `ct`, or empty for both.
    StrView team = {};
    /// Letters of admin flags; empty for everybody.
    StrView access = {};
};

/// The skins behind one command for the chat. The server keeps what each player chooses.
///
///     static const Skins skins{"/skins"};
///     // While the plugin is loaded:
///     skins.open("Skins");
///     skins.add({.name = "Arctic", .model = "arctic", .team = "t"});
struct Skins {
    StrView command;

    bool open(StrView title) const { return live::Answer("skins_open", args().text(title)).ok; }

    bool add(const Skin &skin) const {
        live::Args all = args();
        all.text(skin.name).text_or_none(skin.model).text_or_none(skin.weapon);
        all.text_or_none(skin.view).text_or_none(skin.hand).text_or_none(skin.world);
        all.text_or_none(skin.team).text_or_none(skin.access);
        return live::Answer("skins_add", all).ok;
    }

    /// Opens the menu.
    bool show(Player player) const {
        return live::Answer("skins_show", args().entity(player.edict_index())).ok;
    }
    /// Chooses for the player: `name` empty is the usual look, `weapon` empty the player model.
    bool choose(Player player, StrView name, StrView weapon = {}) const {
        live::Args all = args();
        all.entity(player.edict_index()).text_or_none(name).text_or_none(weapon);
        return live::Answer("skins_choose", all).ok;
    }
    /// The answer holds the name: `skins.chosen(player).text()`, empty for the usual look.
    live::Answer chosen(Player player, StrView weapon = {}) const {
        live::Args all = args();
        return live::Answer("skins_chosen", all.entity(player.edict_index()).text_or_none(weapon));
    }

private:
    live::Args args() const { return live::Args().text(command); }
};

} // namespace cs16
