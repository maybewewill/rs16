// The round and the map.

#pragma once

namespace cs16 {

/// The round being played; every call asks the server.
struct Round {
    float time_left() const { return live::Answer("round_time_left", live::Args()).number(); }
    bool freeze() const { return read("round_freeze") != 0; }
    /// 1 in the first round.
    int32_t number() const { return read("round_number"); }
    int32_t ct_score() const { return read("round_ct_score"); }
    int32_t t_score() const { return read("round_t_score"); }
    /// `integer()`: 1 terrorists, 2 counter-terrorists, 0 draw; nothing while it is played.
    live::Answer winner() const { return {"round_winner", live::Args()}; }
    /// `text()`: carried, dropped, planted, defused or exploded; nothing without a bomb.
    live::Answer bomb() const { return {"round_bomb", live::Args()}; }
    /// Ends the round: 1 terrorists, 2 counter-terrorists, 0 draw. Everybody reads the text in the
    /// middle. False when the round is over already or a plugin does not let it end. While a
    /// `GameMode` runs use its `win`: this does nothing then.
    bool end(int32_t winner, StrView text = {}) const {
        live::Args args;
        args.integer(winner).text(text);
        return live::Answer("end_round", args).integer() != 0;
    }
    /// Seconds until `mp_timelimit` ends the map; 0 without a limit.
    int32_t map_time_left() const { return read("map_time_left"); }
    /// 1 bomb, 2 hostages, 4 VIP, 8 escape.
    int32_t map_objectives() const { return read("map_objectives"); }

private:
    static int32_t read(StrView name) {
        return static_cast<int32_t>(live::Answer(name, live::Args()).integer());
    }
};

} // namespace cs16
