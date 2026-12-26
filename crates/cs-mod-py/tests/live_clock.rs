//! Date and time, what players did, and values that know how old they are.

mod bench;

use std::time::{SystemTime, UNIX_EPOCH};

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, logged, plugin, said};

const TIMES: &str = r#"
@mod.timer(0.2, repeat=False)
def later():
    now = mod.now()
    note(str(now.unix))
    # The middle of a month and of a day: the same everywhere but for the hours.
    then = mod.now(1_000_000_000 + 7 * 86400)
    note(f"{then.year} {then.month} {then.day in (15, 16)} {then.weekday in (6, 0)}")
    text = mod.format_time("%Y-%m-%d %H:%M:%S", then.unix)
    shown = f"{then.year}-0{then.month}-{then.day} "
    note(str(text.startswith(shown)))
    note(str(mod.parse_time(text, "%Y-%m-%d %H:%M:%S") == then.unix))
    note(str(mod.parse_time("soon", "%Y-%m-%d")))
    note(str(mod.format_time("%Y") == str(now.year)))
    for wrong in (-1, 1 << 40, 1 << 62):
        try:
            mod.now(wrong)
        except ValueError:
            note("refused")
    # The last second of 9999 in UTC is in the next year east of there.
    try:
        note(mod.now(253402300799).year == 9999)
    except ValueError:
        note(True)
"#;

#[test]
fn a_plugin_knows_the_date() {
    let times = said(&[("times", TIMES)], 0, 0.5);
    let (now, rest) = times[0].split_once(' ').unwrap();
    let real = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    assert!(real.as_secs().abs_diff(now.parse().unwrap()) < 60, "{now}");
    let expected = "2001 9 True True True True None True refused refused refused True";
    assert_eq!(rest, expected);
}

const VAULTS: &str = r#"
from cs16 import Vault
bank = Vault("Bank")

@mod.timer(0.2, repeat=False)
def later():
    note(f"{bank.get('a')} {bank.get('a', '0')} {bank.written('a')}")
    bank.set("a", "1600")
    bank.set("b", "800")
    bank.set("vip", "yes", keep=True)
    now = mod.now().unix
    note(f"{bank.get('a')} {abs(bank.written('a') - now) < 5} {bank.written('vip')}")
    note(f"{bank.touch('a', now - 1000)} {bank.touch('none')}")
    note(f"{bank.prune(now - 1000)} {bank.prune(now - 500)} {bank.prune(0)}")
    note(",".join(bank.keys()))
    note(f"{bank.remove('b')} {bank.remove('b')} {Vault('other').keys()}")
    try:
        Vault("../bank").get("a")
    except ValueError:
        note("refused")
"#;

const SAME_VAULT: &str = r#"
from cs16 import Vault

@mod.timer(0.4, repeat=False)
def later():
    note(Vault("bank").get("vip"))
"#;

#[test]
fn values_know_how_old_they_are() {
    let said = said(&[("vaults", VAULTS), ("same", SAME_VAULT)], 0, 0.7);
    let expected = "None 0 None 1600 True 0 True False 0 1 0 b,vip True False [] refused";
    assert_eq!(said[0], expected);
    assert_eq!(said[1], "yes");
}

const DUEL: &str = r#"
@mod.timer(2.0, repeat=False)
def fight():
    a, b = mod.players()[:2]
    for p in (a, b):
        p.set_health(100)
        p.set_armor(0)
        p.reset_stats()
    b.entity.damage(20, attacker=a)
    b.entity.damage(30, attacker=a)
    s = a.stats(round=True)
    note(f"{s.hits} {s.damage} {s.kills} {len(s.body)}")
    s = b.stats_from(a)
    note(f"{s.hits} {s.damage} {b.stats_from().damage} {a.stats_from(b).damage}")
    b.entity.damage(500, attacker=a)
    s = a.stats_against(b)
    note(f"{s.kills} {a.stats().kills} {b.stats().deaths} {a.stats(weapon=3).kills}")
    a.reset_stats()
    note(f"{a.stats().kills} {b.stats_from(a).kills}")
    try:
        a.stats(weapon=99)
    except ValueError:
        note("refused")
"#;

#[test]
fn a_plugin_sees_what_players_did() {
    let duel = said(&[("duel", DUEL)], 2, 2.5);
    assert_eq!(duel[0], "2 50 0 8 2 50 50 0 1 1 1 0 0 1 refused");
}

const FIGHT: &str = r#"
from cs16 import Vault

@mod.timer(1.0)
def look():
    total = [p.stats() for p in mod.players()]
    names = ("shots", "hits", "damage", "kills", "deaths")
    sums = [sum([s.shots for s in total]), sum([s.hits for s in total]),
            sum([s.damage for s in total]), sum([s.kills for s in total]),
            sum([s.deaths for s in total])]
    mod.log("ours " + " ".join([str(x) for x in sums]))
    Vault("bank").set("vip", "yes")
"#;

/// The numbers of a real fight fit together, and are those that AMXX plugins read.
#[test]
fn the_numbers_of_a_fight_are_those_of_amxx() {
    let source = plugin("fight", FIGHT);
    let mut host = host_with(&[("fight", &source)]);
    let amxx = include_bytes!("fixtures/stats.amxx");
    host.load_amxx_plugin("stats.amxx", amxx).unwrap();
    let ((), lines) = logged(|| {
        let mut b = Bench::with_host(host);
        b.add_bots(8);
        b.run(60.0);
        // Nobody shoots any more, so that both plugins look at the same numbers.
        let _ = b.server.console_command("bot_stop 1");
        b.run(3.0);
    });
    let told = |by: &str| -> Vec<String> {
        let all = lines.iter().filter_map(|l| l.split_once(by));
        all.map(|(_, sums)| sums.trim().trim_end_matches('"').to_string())
            .collect()
    };
    let (ours, theirs) = (told("ours "), told("sums "));
    let numbers = |sums: &String| -> Vec<i32> {
        let all = sums.split(' ').map(|n| n.parse().unwrap());
        all.collect()
    };
    let last = theirs.last().expect("the AMXX plugin counts");
    let end = numbers(last);
    assert!(end[..3].iter().all(|n| *n > 0), "nobody was hit: {last}");
    assert_eq!(ours.last(), Some(last), "{ours:?} {theirs:?}");
    // Both look once a second, but not in the same frame: theirs lie between two of ours.
    let fits = |a: &[i32], b: &[i32]| a.iter().zip(b).all(|(a, b)| a <= b);
    let ours_in: Vec<_> = ours.iter().map(numbers).collect();
    for sums in theirs.iter().map(numbers) {
        let before = ours_in.iter().rposition(|o| fits(o, &sums));
        let after = ours_in.iter().position(|o| fits(&sums, o));
        assert!(
            after.unwrap_or(ours.len()) <= before.map_or(0, |i| i + 1),
            "{sums:?}: {ours:?} {theirs:?}"
        );
    }
    assert_eq!(told("vault ").last().map(String::as_str), Some("yes"));
}

#[test]
fn the_same_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities""#;
        let (done, lines) = logged(|| {
            let mut b = Bench::with_host(host_with_wasm(id, needs, wasm));
            b.add_bots(2);
            b.run(1.5);
            b.stored(id, "clock").unwrap_or_default()
        });
        let errors: Vec<_> = lines.iter().filter(|l| l.contains("rror")).collect();
        assert!(errors.is_empty(), "{id}: {errors:#?}");
        let expected = "2001 9 true true 1600 true 0 true 1 vip true 1 10 10 0 0";
        assert_eq!(done.trim(), expected, "{id}");
    }
}
