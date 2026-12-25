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
