//! What other plugins hear of the calls of a plugin, and when.

mod bench;

use bench::{host_with, logged, play, play_on, plugin, said};

const THINKER: &str = r#"
made = []

@mod.timer(0.3, repeat=False)
def make():
    e = mod.create_entity("info_target")
    e.nextthink = mod.time + 0.1
    made.append(e)

@mod.hook(HookId.THINK, 0)
def before(e):
    if made and e.entity == made[0]:
        e.entity.remove()
        note(f"pre {mod.create_entity('info_target') is not None} {made[0].valid}")

@mod.hook(HookId.THINK, 1)
def after(e):
    if e.entity is None or e.entity.classname == "info_target":
        note("post")
"#;

#[test]
fn an_entity_may_be_removed_while_it_thinks() {
    let thinker = said(&[("thinker", THINKER)], 0, 1.0);
    assert_eq!(thinker[0], "pre True False");
}

const REVENGE: &str = r#"
@mod.timer(2.0, repeat=False)
def hit():
    a, b = mod.players()[0], mod.players()[1]
    b.damage(5, a)

@mod.hook(HookId.PLAYER_TAKE_DAMAGE, 0)
def hurt(e):
    if e.damage == 5 and e.attacker is not None:
        note("hurt")
        e.attacker.slay()
        # A live call: the attacker is dead when it comes back.
        note(f"alive={e.attacker.entity.deadflag == 0}")
        note("end")

@mod.hook(HookId.PLAYER_KILLED, 1)
def killed(e):
    note(f"killed:{e.victim.slot}")
"#;

const WITNESS: &str = r#"
@mod.hook(HookId.PLAYER_KILLED, 1)
def killed(e):
    note(f"killed:{e.victim.slot}")
"#;

#[test]
fn the_attacker_may_die_in_player_take_damage() {
    let both = said(&[("revenge", REVENGE), ("witness", WITNESS)], 2, 1.0);
    // Its own hook runs right after the callback that caused it, not inside.
    assert_eq!(both[0], "hurt alive=False end killed:0");
    assert_eq!(both[1], "killed:0");
}

const PING: &str = r#"
@mod.timer(2.0, repeat=False)
def begin():
    p = mod.players()[0]
    p.set_max_health(100000); p.health = 100000
    p.damage(1, None)

count = 0

@mod.hook(HookId.PLAYER_TAKE_DAMAGE, 1)
def again(e):
    global count
    count += 1
    mod.storage.set("said", str(count))
    e.victim.damage(1, None)
"#;

const PONG: &str = r#"
count = 0

@mod.hook(HookId.PLAYER_TAKE_DAMAGE, 1)
def again(e):
    global count
    count += 1
    mod.storage.set("said", str(count))
    e.victim.damage(1, None)
    e.victim.entity.fuser4
"#;

#[test]
fn two_plugins_that_answer_each_other_come_to_an_end() {
    let (counts, lines) = logged(|| play(&[("ping", PING), ("pong", PONG)], 1, 1.5));
    for count in counts {
        let count: u32 = count.parse().unwrap();
        assert!((2..=600).contains(&count), "{count}");
    }
    let told = lines.iter().filter(|l| l.contains("without end")).count();
    assert!((1..=2).contains(&told), "{told}: {lines:#?}");
}

const FIRST: &str = r#"
@mod.hook(HookId.CLIENT_COMMAND, 0, priority=1)
def _unused(e):
    pass

@mod.hook(HookId.PLAYER_SPAWN, 1, priority=1)
def spawn(e):
    e.player.armor = 77
    e.player.entity.velocity = (0, 0, 33)
    note(f"{e.player.armor} {e.player.entity.velocity[2]:.0f}")
"#;

const SECOND: &str = r#"
@mod.hook(HookId.PLAYER_SPAWN, 1, priority=2)
def spawn(e):
    note(f"{e.player.armor} {e.player.entity.velocity[2]:.0f}")
"#;

#[test]
fn the_next_plugin_sees_what_the_one_before_it_did() {
    let both = said(&[("first", FIRST), ("second", SECOND)], 1, 0.2);
    for one in both {
        assert!(one.starts_with("77 33"), "{one}");
    }
}

const SHARED: &str = r#"
def named(name):
    return [e for e in mod.entities("info_target") if e.targetname == name][0]

# The clock starts at 1.
@mod.timer(2.0, repeat=False)
def meet():
    e = named("from_amxx")
    note(f"{e.iuser1} {e.vuser1[2]:.0f} {e.euser1 == e}")
    mine = mod.create_entity("info_target")
    mine.targetname = "from_python"
    mine.iuser1 = 40

@mod.timer(2.5, repeat=False)
def back():
    note(str(named("from_python").iuser2))
"#;

#[test]
fn a_plugin_of_amxx_sees_the_same_entities() {
    let mut host = host_with(&[("shared", &plugin("shared", SHARED))]);
    let amxx = include_bytes!("fixtures/shared_state.amxx");
    host.load_amxx_plugin("shared_state.amxx", amxx).unwrap();
    let (said, lines) = logged(|| play_on(host, &[("shared", "")], 0, 1.5));
    assert_eq!(said[0], "11 3 True 41", "{lines:#?}");
}

const MANY: &str = r#"
heard = {}
done = {"hurt": 0, "killed": 0, "death": 0}

def count(what):
    heard[what] = heard.get(what, 0) + 1

@mod.timer(2.0, repeat=False)
def nuke():
    heard.clear()
    for p in mod.players(alive_only=True):
        p.health = 2000
        p.armor = 0
        for _ in range(20):
            p.entity.damage(100)
        done["hurt"] += 20
        done["killed"] += 1
        done["death"] += 1

@mod.timer(2.2, repeat=False)
def later():
    note(f"{heard == done} {done['killed'] > 5} {heard} {done}")

@mod.hook(HookId.PLAYER_TAKE_DAMAGE, 1)
def hurt(e):
    count("hurt")

@mod.hook(HookId.PLAYER_KILLED, 1)
def killed(e):
    count("killed")

@mod.hook(HookId.PLAYER_DEATH, 1)
def death(e):
    count("death")
"#;

/// Twenty hits for everybody who lives, and the last one kills: far more than 64 hooks.
#[test]
fn a_plugin_hears_of_everything_it_did_to_a_full_server() {
    let heard = said(&[("many", MANY)], 28, 2.0);
    assert!(heard[0].starts_with("True True"), "{}", heard[0]);
}

const IN_ORDER: &str = r#"
@mod.timer(2.0, repeat=False)
def both():
    a, b, c = mod.players()[:3]
    # At once, and heard of when the callback is over.
    a.entity.damage(10)
    b.entity.damage(10)
    # When the callback is over.
    c.damage(20)

@mod.hook(HookId.PLAYER_TAKE_DAMAGE, 1)
def hurt(e):
    note(f"hurt:{e.victim.slot}")
"#;

#[test]
fn a_plugin_hears_of_what_it_did_in_the_order_it_did_it() {
    let heard = said(&[("in_order", IN_ORDER)], 3, 1.5);
    let hits: Vec<&str> = heard[0]
        .split(' ')
        .filter(|w| w.starts_with("hurt:"))
        .collect();
    assert_eq!(hits, ["hurt:0", "hurt:1", "hurt:2"]);
}

const ITSELF: &str = r#"
count = [0]

@mod.timer(2.0, repeat=False)
def begin():
    p = mod.players()[0]
    p.set_max_health(100000); p.health = 100000
    p.entity.damage(1)

@mod.hook(HookId.PLAYER_TAKE_DAMAGE, 1)
def again(e):
    count[0] += 1
    mod.storage.set("said", str(count[0]))
    e.victim.entity.damage(1)
    e.victim.damage(1, None)

@mod.timer(2.5, repeat=False)
def later():
    mod.storage.set("first", str(count[0]))
"#;

/// It is told in the log, and the plugin goes on to hear of what comes later.
#[test]
fn a_hook_that_causes_itself_comes_to_an_end() {
    let (counts, lines) = logged(|| play(&[("itself", ITSELF)], 1, 3.0));
    let count: u32 = counts[0].parse().unwrap();
    assert!((64..=2000).contains(&count), "{count}");
    let told = lines.iter().filter(|l| l.contains("in one callback"));
    assert_eq!(told.count(), 1, "{lines:#?}");
}
