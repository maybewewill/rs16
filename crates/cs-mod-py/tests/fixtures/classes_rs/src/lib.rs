//! The classes in Rust: each function does what the test of its class expects. The plugin in Go
//! does the same.

use cs_mod_sdk::live::Answer;
use cs_mod_sdk::{Camera, Currency, Entity, GameMode, HostBridge, Hud, Item, Player, PlayerClass, PlayerData, Prop, Scheduler, Shop, Side, Skin, Skins, Zone};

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
    let currency = Currency {
        data: "",
        field: "points",
    };
    SKINS.open_with(host, "Skins", currency)?;
    let arctic = Skin {
        name: "Arctic",
        model: "arctic",
        ..Skin::default()
    };
    SKINS.add(host, arctic)?;
    let vip = Skin {
        name: "Vip",
        model: "vip",
        price: 5000,
        ..Skin::default()
    };
    SKINS.add(host, vip)?;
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
    let given = SKINS.give(host, p, "Vip", "")? && SKINS.owns(host, p, "Vip", "")?;
    let taken = SKINS.take(host, p, "Vip", "")? && !SKINS.owns(host, p, "Vip", "")?;
    note(host, "skins", if given && taken { "own" } else { "bad" });
    Ok(())
}

const ZONE: Zone = Zone("home");
const HELLO: Hud = Hud {
    x: 0.5,
    y: 0.1,
    priority: 3,
    ..Hud::named("hello")
};

fn zones(host: &mut impl HostBridge) -> Answer<()> {
    ZONE.on_enter(host, |host, _| {
        let at = ZONE.time(host).unwrap_or_default();
        note(host, "zones", if at > 1.0 { "enter" } else { "when" });
    })?;
    ZONE.on_leave(host, |host, _| note(host, "zones", "leave"))?;
    ZONE.on_inside(host, 30.0, |host, _| note(host, "zones", "inside"))?;
    Scheduler::after(1.0).run(host, |host| {
        let done = ring(host);
        told(host, "zones", done);
    })?;
    Ok(())
}

fn ring(host: &mut impl HostBridge) -> Answer<()> {
    let p = Player::new(0);
    let first = ZONE.add_round(host, [0.0; 3], 9000.0, None)?;
    let has = ZONE.has(host, p)? && ZONE.players(host)?.len() == 1;
    note(host, "zones", if has { "true" } else { "false" });
    let corner = 1.0;
    let far = ZONE.add(host, [corner; 3], [corner + 1.0; 3])?;
    let gone = ZONE.remove(host, far)?;
    note(host, "zones", if gone { "true" } else { "false" });
    ZONE.show(host, p, 1.0, [255, 0, 0])?;
    ZONE.resize(host, first, 0.0, 1.0, Some([0.0; 3]))?;
    HELLO.show(host, p, "hello", 5.0)?;
    Scheduler::after(0.5).run(host, move |host| {
        let done = HELLO.clear(host, None);
        told(host, "zones", done);
    })?;
    Ok(())
}

const C4: Prop = Prop {
    name: "c4",
    size: [40.0; 3],
    ..Prop::of("models/w_c4.mdl")
};

fn props(host: &mut impl HostBridge) -> Answer<()> {
    C4.open(host)?;
    C4.on_touch(host, |host, _, entity| {
        note(host, "props", "touch");
        let done = entity.remove(host);
        told(host, "props", done);
        let all = C4.all(host).map_or(9, |all| all.len());
        note(host, "props", if all == 0 { "gone" } else { "there" });
    })?;
    C4.on_arrive(host, |host, _| note(host, "props", "arrived"))?;
    Scheduler::after(1.0).run(host, |host| {
        let done = fly(host);
        told(host, "props", done);
    })?;
    Ok(())
}

fn fly(host: &mut impl HostBridge) -> Answer<()> {
    let entity = C4.add(host, [0.0, 9000.0, 0.0], 0.0)?.unwrap_or(Entity(0));
    C4.go(host, entity, &[[0.0, 8000.0, 0.0]], 0.5, false)?;
    let all = C4.all(host)?;
    note(host, "props", if all == [entity] { "one" } else { "none" });
    Scheduler::after(1.0).run(host, move |host| {
        let there = Entity(1).get::<[f32; 3]>(host, "origin");
        let done = there.and_then(|at| entity.set(host, "origin", at));
        told(host, "props", done);
    })?;
    Ok(())
}

const TANK: PlayerClass = PlayerClass {
    health: Some(500.0),
    armor: Some(100.0),
    weapons: Some("m249 deagle"),
    glow: Some([0, 0, 255]),
    menu: "/class",
    voice: Some(80.0),
    ..PlayerClass::named("Tank")
};
const SHOP: Shop = Shop("/shop");
const CLASSES: Shop = Shop("/classes");

fn shops(host: &mut impl HostBridge) -> Answer<()> {
    TANK.open(host)?;
    TANK.on_begin(host, |host, player| player.say(host, "a tank"))?;
    TANK.ability(host, "Boom", "use", 60.0, |host, player| {
        player.say(host, "boom");
    })?;
    SHOP.open(host, "Shop", None, true)?;
    let for_tanks = Item {
        class: "Tank",
        ..Item::new("For tanks", 0)
    };
    SHOP.item(host, for_tanks, |_, _| ())?;
    SHOP.item(host, Item::new("Tank", 0), |host, player| {
        let done = TANK.give(host, player);
        done.is_ok() && TANK.has(host, player) == Ok(true)
    })?;
    let points = Currency {
        data: "",
        field: "points",
    };
    CLASSES.open(host, "Classes", Some(points), true)?;
    CLASSES.item(host, Item::new("Free", 0), |_, _| ())?;
    CLASSES.item(host, Item::new("Reason", 0), |_, _| "not today")
}

const MODE: GameMode = GameMode {
    countdown: 1.0,
    infect: true,
    auto: true,
    ..GameMode::named("Tanks")
};

fn modes(host: &mut impl HostBridge) -> Answer<()> {
    MODE.open(host)?;
    MODE.side(
        host,
        Side {
            team: "ct",
            ..Side::named("others")
        },
    )?;
    MODE.side(
        host,
        Side {
            class: "Tank",
            team: "t",
            first: 0.75,
            ..Side::named("tanks")
        },
    )?;
    MODE.on_round(host, |host| note(host, "modes", "round"))?;
    MODE.on_countdown(host, |host, left| note(host, "modes", &format!("left{left}")))?;
    MODE.on_begin(host, |host| {
        note(host, "modes", "begin");
        let done = bite(host);
        told(host, "modes", done);
    })?;
    MODE.on_infect(host, |host, _, _| note(host, "modes", "infect"))?;
    MODE.on_end(host, |host, side| {
        note(host, "modes", &format!("end-{}", side.unwrap_or_default()));
        let done = MODE.stop(host);
        told(host, "modes", done);
    })
}

/// The one who is left joins the others.
fn bite(host: &mut impl HostBridge) -> Answer<()> {
    let one = MODE.players(host, "others")?[0];
    let by = MODE.players(host, "tanks")?[0];
    if MODE.running(host)? && MODE.side_of(host, one)?.as_deref() == Some("others") {
        one.damage(host, Some(by), 9000.0, 0);
    }
    Ok(())
}

const CAMERA: Camera = Camera("eye");

fn camera(host: &mut impl HostBridge) -> Answer<()> {
    CAMERA.open(host)?;
    CAMERA.on_end(host, |host, _| note(host, "camera", "end"))?;
    Scheduler::after(1.0).run(host, |host| {
        let (p, way) = (Player::new(0), [[0.0, 0.0, 500.0], [9.0, 0.0, 500.0]]);
        let look = Some([0.0_f32; 3].into());
        let there = CAMERA.fly(host, p, &way, 0.5, look, false);
        let there = there == Ok(true) && CAMERA.stop(host, p) == Ok(true);
        let again = CAMERA.fly(host, p, &way, 0.5, None, false);
        note(host, "camera", &format!("{}", there && again == Ok(true)));
    })?;
    Ok(())
}

fn init(host: &mut impl HostBridge) -> i32 {
    let done = tasks(host);
    told(host, "tasks", done);
    let done = data(host);
    told(host, "data", done);
    let done = skins(host);
    told(host, "skins", done);
    let done = zones(host);
    told(host, "zones", done);
    let done = props(host);
    told(host, "props", done);
    let done = shops(host);
    told(host, "shops", done);
    let done = modes(host);
    told(host, "modes", done);
    let done = camera(host);
    told(host, "camera", done);
    0
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
}
