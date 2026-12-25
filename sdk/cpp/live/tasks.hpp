// Functions that run later.

#pragma once

namespace cs16 {

/// One task, by its number or its name.
struct Task {
    int64_t id = 0;
    StrView name;

    static Task named(StrView name) { return {0, name}; }

    explicit operator bool() const { return id != 0; }
    live::Args args() const {
        live::Args args;
        return name.empty() ? args.integer(id) : args.text(name);
    }

    /// False when it has ended already.
    bool cancel() const { return live::Answer("task_cancel", args()).integer() != 0; }
    /// It runs after this time, and from then on in this distance.
    bool change(float seconds) const {
        return live::Answer("task_change", args().number(seconds)).integer() != 0;
    }
    bool exists() const { return live::Answer("task_exists", args()).integer() != 0; }
    /// The seconds until it runs next; 0 when there is no such task.
    float left() const { return live::Answer("task_left", args()).number(); }
};

/// Makes tasks. They end with the map; one that is made while the plugin is loaded starts again
/// with every map. The answer is no task (`!task`) when the server refuses it.
///
///     Scheduler().after(5.0f, [] { print_all("five seconds"); });
///     Scheduler{.name = "count"}.every(1.0f, 10, count);
struct Scheduler {
    /// A new task takes the place of the old one with its name.
    StrView name = {};
    /// It goes on after a map change with the time that was left.
    bool keep = false;

    Task after(float seconds, void (*func)()) const {
        return start("task_after", seconds, -1, 0, live::plain(func));
    }
    /// For a player: the task ends when they leave.
    Task after(Player player, float seconds, void (*func)(Player)) const {
        return start("task_after", seconds, -1, player.edict_index(), live::for_player(func));
    }
    /// Again and again in this distance; `times` 0 is without end.
    Task every(float seconds, int32_t times, void (*func)()) const {
        return start("task_every", seconds, times, 0, live::plain(func));
    }
    Task every(Player player, float seconds, int32_t times, void (*func)(Player)) const {
        return start("task_every", seconds, times, player.edict_index(), live::for_player(func));
    }
    Task next_frame(void (*func)()) const { return after(0.0f, func); }

private:
    Task start(StrView call, float seconds, int32_t times, int64_t player, live::Func func) const {
        int32_t id = live::keep(func);
        live::Args args;
        args.number(seconds).integer(id);
        if (times >= 0) {
            args.integer(times);
        }
        args.entity(player);
        (name.empty() ? args.none() : args.text(name)).integer(keep ? 1 : 0);
        if (id == 0 || !live::Answer(call, args).ok) {
            live::drop(id);
            return Task();
        }
        return {id, StrView()};
    }
};

} // namespace cs16
