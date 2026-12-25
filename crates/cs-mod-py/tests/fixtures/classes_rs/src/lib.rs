//! The classes in Rust: each function does what the test of its class expects. The plugin in Go
//! does the same.

use cs_mod_sdk::live::Answer;
use cs_mod_sdk::{HostBridge, Player, PlayerData, Scheduler, Skin, Skins};

cs_mod_sdk::cs16_wasm_host_bridge!();

fn note(host: &mut impl HostBridge, key: &str, word: &str) {
    let before = host.storage_get(key).unwrap_or_default();
    host.storage_set(key, &format!("{before}{word} "));
}

fn told<T>(host: &mut impl HostBridge, key: &str, done: Answer<T>) {
    if let Err(why) = done {
        note(host, key, &why);
    }
}

fn tasks(host: &mut impl HostBridge) -> Answer<()> {
    let mut runs = 0;
    Scheduler::every(0.1, 3).run(host, move |host| {
        runs += 1;
        note(host, "tasks", &format!("tick{runs}"));
    })?;
    // Asked for in a task, for a player.
    Scheduler::after(1.0).run(host, |host| {
        let done = bound(host);
        told(host, "tasks", done);
    })?;
    Ok(())
}

fn bound(host: &mut impl HostBridge) -> Answer<()> {
    Scheduler::next_frame().run_for(host, Player::new(0), |host, player| {
        note(host, "tasks", &format!("slot{}", player.slot()));
    })?;
    let task = Scheduler::after(9.0)
        .name("door")
        .run(host, |host| note(host, "tasks", "never"))?;
    let door = Scheduler::named("door");
    let (there, left) = (door.exists(host)?, task.left(host)?);
    let gone = task.cancel(host)? && !door.exists(host)?;
    note(host, "tasks", &format!("{there} {left:?} {gone}"));
    let refused = Scheduler::after(-1.0).run(host, |_| ());
    note(
        host,
        "tasks",
        if refused.is_err() { "refused" } else { "done" },
    );
    Ok(())
}

const DATA: PlayerData = PlayerData::own();
const BANK: PlayerData = PlayerData::shared("bank");

fn data(host: &mut impl HostBridge) -> Answer<()> {
    DATA.open(host, &[("points", 0.into()), ("skin", "none".into())])?;
    BANK.open(host, &[("share", 0.25f32.into())])?;
    Scheduler::after(0.9).run(host, |host| {
        let done = values(host);
        told(host, "data", done);
    })?;
    Ok(())
}

fn values(host: &mut impl HostBridge) -> Answer<()> {
    let p = Player::new(0);
    let points: i32 = DATA.get(host, p, "points")?;
    let skin: String = DATA.get(host, p, "skin")?;
    note(host, "data", &format!("{points} {skin}"));
    DATA.set(host, p, "points", 5)?;
    DATA.set(host, p, "skin", "pirate")?;
    let points = DATA.add(host, p, "points", 10)?;
    let skin: String = DATA.get(host, p, "skin")?;
    let share = BANK.add(host, p, "share", 0.25f32)?;
    let saved = DATA.saved(host, p)?;
    note(host, "data", &format!("{points} {skin} {share} {saved}"));
    let refused = DATA.set(host, p, "points", "many");
    note(
        host,
        "data",
        if refused.is_err() { "refused" } else { "done" },
    );
    Ok(())
}

const SKINS: Skins = Skins("/skins");

fn skins(host: &mut impl HostBridge) -> Answer<()> {
    SKINS.open(host, "Skins")?;
    let arctic = Skin {
        name: "Arctic",
        model: "arctic",
        ..Skin::default()
    };
    SKINS.add(host, arctic)?;
    Scheduler::after(0.8).run(host, |host| {
        let done = choose(host);
        told(host, "skins", done);
    })?;
    Ok(())
}

fn choose(host: &mut impl HostBridge) -> Answer<()> {
    let p = Player::new(0);
    let before = SKINS.chosen(host, p, "")?;
    note(host, "skins", before.as_deref().unwrap_or("none"));
    SKINS.choose(host, p, "Arctic", "")?;
    let after = SKINS.chosen(host, p, "")?;
    note(host, "skins", after.as_deref().unwrap_or("none"));
    SKINS.show(host, p)?;
    let refused = SKINS.choose(host, p, "Arctic", "ak47");
    note(
        host,
        "skins",
        if refused.is_err() { "refused" } else { "done" },
    );
    Ok(())
}

fn init(host: &mut impl HostBridge) -> i32 {
    let done = tasks(host);
    told(host, "tasks", done);
    let done = data(host);
    told(host, "data", done);
    let done = skins(host);
    told(host, "skins", done);
    0
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
}
