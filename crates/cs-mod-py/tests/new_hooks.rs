//! The hooks that came with the plugin core: each is called, with what the guide promises.

mod bench;
mod plain;

use bench::{Bench, host_with, map, plugin, said, walls};

/// Notes the first call of each hook.
const LISTENER: &str = r#"
seen = []

def first(name, text):
    if name not in seen:
        seen.append(name)
        note(name + ":" + text)

@mod.hook("player_duck", 0)
def duck(e):
    first("duck", str(e.player.slot == e.slot))

@mod.hook("player_reset_max_speed", 1)
def speed(e):
    first("speed", str(e.player.slot == e.slot))

@mod.hook("player_respawn", 0)
def respawn(e):
    first("respawn", str(e.player.slot == e.slot))

@mod.hook("weapon_animation", 1)
def anim(e):
    first("anim", str(e.anim >= 0 and e.weapon_id > 0))

@mod.hook("weapon_idle", 0)
def idle(e):
    first("idle", str(e.weapon_id > 0))
"#;

#[test]
fn what_happens_all_the_time_is_told() {
    let source = plugin("listener", LISTENER);
    let mut b = Bench::with_host(host_with(&[("listener", &source)]));
    b.add_bots(4);
    b.run(3.0);
    let _ = b.server.console_command("sv_restart 1");
    b.run(3.0);
    let said = b.stored("listener", "said").unwrap();
    let words = ["duck", "speed", "respawn", "anim", "idle"];
    for word in words.map(|w| format!("{w}:True")) {
        assert!(said.contains(&word), "no {word} in {said}");
    }
}

const WHO: &str = r#"
@mod.hook("client_authorized", 1)
def authorized(e):
    note(f"{e.slot}={e.authid}")

@mod.hook("post_usercmd", 1)
def command(e):
    if e.msec > 0 and not mod.storage.get("ran"):
        mod.storage["ran"] = "yes"
"#;

#[test]
fn bots_are_known_once_on_every_map() {
    let source = plugin("who", WHO);
    let mut b = Bench::with_host(host_with(&[("who", &source)]));
    b.add_bots(2);
    b.run(1.0);
    let known = |b: &Bench| b.stored("who", "said").unwrap().matches("=BOT").count();
    assert_eq!(known(&b), 2, "{:?}", b.stored("who", "said"));
    assert_eq!(b.stored("who", "ran").as_deref(), Some("yes"));
    b.server.change_map(map());
    b.run(1.0);
    b.add_bots(1);
    let after = b.server.fake_client_count();
    assert!(after > 0);
    assert_eq!(known(&b), 2 + after);
}

const STOPPER: &str = r#"
@mod.hook("player_duck", 0)
def duck(e):
    return HookAction.SUPERCEDE

@mod.hook("weapon_holster", 0)
def holster(e):
    note(f"holster:{e.weapon_id > 0}")
    return HookAction.SUPERCEDE

@mod.hook("player_trace_attack", 0)
def hit(e):
    note(f"hit:{e.hitgroup}:{e.damage > 0}:{e.attacker_slot != e.victim_slot}:{len(e.direction)}")
    e.damage = 0
"#;

#[test]
fn a_plugin_may_stop_them() {
    // It has to run, whatever the bots do.
    let source = plugin("stopper", STOPPER);
    let mut b = Bench::with_host(host_with(&[("stopper", &source)]));
    b.add_bots(6);
    b.run(20.0);
    assert!(b.active("stopper"));
    let said = b.stored("stopper", "said").unwrap_or_default();
    println!("{said}");
    assert!(!said.contains("False"), "{said}");
}

const TEAMS: &str = r#"
spot = []

@mod.hook("team_change", 1)
def changed(e):
    if spot:
        note(f"{e.old_team}->{e.team}:{e.player.team == e.team}")

@mod.hook("spawn_point", 0)
def where(e):
    if spot:
        e.spot = spot[0]

@mod.timer(2.0, repeat=False)
def go():
    e = mod.create_entity("info_target")
    e.origin = (900.0, 800.0, 700.0)
    spot.append(e)
    p = mod.players()[0]
    new = 3 - p.team
    p.set_team(new)
    p.respawn()

@mod.hook("player_spawn", 1)
def spawned(e):
    if spot:
        note(f"at:{int(e.player.entity.origin[0])}:{int(e.player.entity.origin[2])}")
"#;

#[test]
fn a_new_team_is_told_and_the_spawn_point_is_the_plugins() {
    let said = &said(&[("teams", TEAMS)], 1, 2.5)[0];
    assert!(
        said.contains("1->2:True") || said.contains("2->1:True"),
        "{said}"
    );
    assert!(said.contains("at:900:701"), "{said}");
}

const BOXES: &str = r#"
@mod.hook("weapon_box_dropped", 1)
def dropped(e):
    note(f"{e.entity.classname}:{e.entity.model}:{e.player.slot == e.slot}:{e.weapon_id > 0}")
    e.entity.netname = "mine"

@mod.timer(2.0, repeat=False)
def drop():
    mod.players()[0].drop_slot(2)

@mod.timer(2.2, repeat=False)
def look():
    note(" ".join([b.netname for b in mod.entities("weaponbox")]))
"#;

#[test]
fn a_dropped_weapon_has_its_model_when_it_is_told() {
    let said = &said(&[("boxes", BOXES)], 1, 2.5)[0];
    assert!(said.contains("weaponbox:models/w_"), "{said}");
    assert!(!said.contains("w_weaponbox"), "{said}");
    assert!(
        said.contains(":True:True") && said.contains("mine"),
        "{said}"
    );
}

const ENDLESS: &str = r#"
@mod.hook("round_end_check", 0)
def check(e):
    if mod.cvar("mp_c4timer") == "45":
        note("kept")
        return HookAction.SUPERCEDE

@mod.hook("round_end", 1)
def over(e):
    note("over")

# The game has begun, which is the end of a round, too.
@mod.timer(6.0, repeat=False)
def kill():
    note("now")
    for p in mod.players():
        p.slay()
"#;

#[test]
fn a_round_goes_on_while_a_plugin_wants_it() {
    let run = |timer: &str| {
        let source = plugin("endless", ENDLESS);
        let mut b = Bench::with_host(host_with(&[("endless", &source)]));
        let _ = b.server.console_command(&format!("mp_c4timer {timer}"));
        b.add_bots(4);
        b.run(6.5);
        let said = b.stored("endless", "said").unwrap_or_default();
        said.split_once("now").unwrap().1.to_string()
    };
    let (kept, vanilla) = (run("45"), run("30"));
    assert!(kept.contains("kept") && !kept.contains("over"), "{kept}");
    assert!(vanilla.contains("over"), "{vanilla}");
}

/// Lets nobody win, and wants another end inside of the one it is asked about.
const NO_WINNER: &str = r#"
@mod.hook("round_end", 0)
def before(e):
    note(f"asked:{e.winner}:{mod.end_round(1)}")
    if e.winner:
        return HookAction.SUPERCEDE

@mod.hook("round_end", 1)
def after(e):
    note(f"over:{e.winner}")
"#;

const ENDS: &str = r#"
@mod.console_command("x_win")
def win(player, args):
    note(mod.end_round(2, 'Enough'))
    for p in mod.players():
        p.slay()

@mod.console_command("x_draw")
def draw(player, args):
    note(mod.end_round(0))
"#;

#[test]
fn the_end_of_a_round_is_counted_once_and_only_when_it_comes() {
    let (judge, ends) = (plugin("judge", NO_WINNER), plugin("ends", ENDS));
    let mut b = Bench::with_host(host_with(&[("judge", &judge), ("ends", &ends)]));
    b.add_bots(4);
    let points = |b: &Bench| {
        let game = b.server.game().inner.state();
        (game.num_terrorist_wins, game.num_ct_wins)
    };
    b.run(6.0);
    let begun = b.stored("judge", "said").unwrap().len();
    let _ = b.server.console_command("x_win");
    b.run(0.1);
    assert_eq!(points(&b), (0, 0));
    let _ = b.server.console_command("x_draw");
    b.run(0.1);
    assert_eq!(b.stored("ends", "said").unwrap(), "False True ");
    let said = b.stored("judge", "said").unwrap().split_off(begun);
    assert!(said.starts_with("asked:2:False asked:"), "{said}");
    assert!(said.ends_with(" asked:0:False over:0 "), "{said}");
    assert_eq!(said.matches("over").count(), 1, "{said}");
    assert_eq!(points(&b), (0, 0));
}

const CVARS: &str = r#"
@mod.hook("cvar_changed", 1)
def changed(e):
    note(f"{e.cvar}:{e.old}:{e.new}")
"#;

#[test]
fn a_changed_cvar_is_told_once_and_the_password_never() {
    let source = plugin("cvars", CVARS);
    let mut b = Bench::with_host(host_with(&[("cvars", &source)]));
    b.run(0.2);
    for line in ["mp_c4timer 21", "rcon_password hidden", "mp_c4timer 22"] {
        let _ = b.server.console_command(line);
        b.run(0.1);
    }
    let _ = b.server.console_command("mp_c4timer 22");
    b.run(0.1);
    let said = b.stored("cvars", "said").unwrap();
    assert!(said.contains(":21 mp_c4timer:21:22 "), "{said}");
    assert_eq!(said.matches("mp_c4timer").count(), 2, "{said}");
    assert!(
        !said.contains("hidden") && !said.contains("rcon_password"),
        "{said}"
    );
}

#[test]
fn a_hook_that_never_comes_is_refused() {
    let body = r#"
told = {}

def never(ev):
    pass

for name, phase in (
    ("log_event", "pre"), ("team_change", 0), ("team_change", 1), ("player_death", "pre"),
    ("players_should_collide", "post"), ("round_start", "later"), ("no_such_hook", "pre"),
):
    try:
        mod.hook(name, phase)(never)
        told[f"{name} {phase}"] = "taken"
    except ValueError as why:
        told[f"{name} {phase}"] = str(why)

def on_init():
    for key in told:
        mod.storage.set(key, told[key])
"#;
    let b = Bench::new(&[("deaf", &plugin("deaf", body))]);
    let said = |key: &str| b.stored("deaf", key).unwrap();
    for (key, why) in [
        ("log_event pre", "only the phase \"post\""),
        ("team_change 0", "only the phase \"post\""),
        ("player_death pre", "only the phase \"post\""),
        ("players_should_collide post", "only the phase \"pre\""),
        ("round_start later", "\"pre\" or \"post\""),
        ("no_such_hook pre", "no_such_hook"),
    ] {
        assert!(said(key).contains(why), "{key}: {}", said(key));
    }
    assert_eq!(said("team_change 1"), "taken");
}

const BLAST: &str = r#"
made = []

@mod.timer(1.0, repeat=False)
def blast():
    lamp = mod.create_entity("info_target")
    lamp.origin = (900.0, 900.0, 900.0)
    lamp.set_size((-8, -8, -8), (8, 8, 8))
    lamp.solid = 2
    bomb = mod.create_entity("env_explosion")
    bomb.origin = (940.0, 900.0, 900.0)
    bomb.key_value("iMagnitude", "100")
    bomb.targetname = "bomb"
    bomb.spawn()
    made.append(lamp)
    fuse = mod.create_entity("trigger_auto")
    fuse.key_value("target", "bomb")
    fuse.spawn()

@mod.hook("entity_take_damage", 0)
def hurt(e):
    if made and e.entity == made[0]:
        note(f"{e.takes_damage}:{0 < e.damage < 100}:{e.damage_bits & 64}:{e.inflictor.classname}")
"#;

#[test]
fn a_blast_tells_of_an_entity_that_takes_no_damage() {
    let said = &said(&[("blast", BLAST)], 1, 1.5)[0];
    assert_eq!(said, "False:True:64:env_explosion");
}

/// Bots shoot at each other; every bullet that hits one is sent up into the sky.
const PORTAL: &str = r#"
@mod.hook("bullet", 0)
def hit(e):
    if e.entity is None or e.start[2] > 2000:
        return
    first = "said" not in mod.storage
    mod.redirect_bullet((e.end[0], e.end[1], 3000.0), (0.0, 0.0, 1.0))
    if first:
        flown = sum((b - a) ** 2 for a, b in zip(e.start, e.end)) ** 0.5
        gun = e.shooter.origin
        near = abs(gun[0] - e.start[0]) + abs(gun[1] - e.start[1])
        size = sum(n * n for n in e.normal)
        note(f"{e.shooter.classname}:{e.entity.classname}:{e.weapon_id > 0}:{e.damage > 0}")
        note(f"{flown > 0}:{near < 1}:{0.99 < size < 1.01}")

@mod.hook("player_take_damage", 1)
def hurt(e):
    if e.damage_bits & 2:
        note("hurt")

@mod.timer(1.0, repeat=False)
def late():
    try:
        mod.redirect_bullet((0.0, 0.0, 0.0), (1.0, 0.0, 0.0))
    except RuntimeError as wrong:
        mod.storage.set("late", str(wrong))
"#;

#[test]
fn a_bullet_is_told_and_sent_elsewhere() {
    let source = plugin("portal", PORTAL).replace("\"entities\",", "\"entities\", \"weapons\",");
    // Whoever falls for ever hits nobody.
    let mut b = Bench::on_map(host_with(&[("portal", &source)]), walls());
    b.add_bots(6);
    b.run(20.0);
    assert!(b.active("portal"));
    let said = b.stored("portal", "said").unwrap_or_default();
    assert_eq!(said.trim(), "player:player:True:True True:True:True");
    let late = b.stored("portal", "late").unwrap_or_default();
    assert!(late.contains("only in the hook"), "{late}");
}

const FLASH: &str = r#"
# None until the first one is thrown: a spawn fades, too.
stop = [None]

@mod.hook("player_blind", 0)
def blind(e):
    note(e.attacker_slot == e.slot, 0 < e.alpha <= 255, e.seconds > 0.0, e.hold > 0.0)
    if stop[0]:
        return HookAction.SUPERCEDE

@mod.hook("user_message", 0, only="ScreenFade")
def fade(e):
    if stop[0] is not None:
        note("white")

@mod.console_command("flash")
def flash(p, args):
    stop[0] = args[0] == "no"
    note(args[0])
    p.give_item("weapon_flashbang")
    p.run_command("weapon_flashbang")
"#;

#[test]
fn a_flash_is_told_and_stopped() {
    let source = plugin("shades", FLASH).replace("\"entities\",", "\"entities\", \"client_cmd\",");
    let host = host_with(&[("shades", &source)]);
    let configs = std::env::temp_dir();
    let files = cs_engine::ServerAssets::default();
    let mut b = plain::Bench::on_map(host, &[], files, walls(), &configs);
    let who = b.join("One", 1, false);
    for command in ["flash yes", "flash no"] {
        b.send(who, command);
        b.run(1.5);
        b.press(who, 1);
        b.run(4.0);
    }
    b.finish();
    let all = b.server.game().host.stored("shades").unwrap();
    let told = "True True True True";
    let said = all.get("said").map(|s| s.trim());
    assert_eq!(said, Some(format!("yes {told} white no {told}").as_str()));
}
