//! Says which places the map has, then changes them. The plugin in Go does the same.

use cs_mod_sdk::{
    HookAction, HostBridge, Player, Spot, add_place, change_place, note_place, place, place_in_view, places, places_near, places_revision, remove_place,
    save_places, unsaved_places,
};

cs_mod_sdk::cs16_wasm_host_bridge!();

fn init(host: &mut impl HostBridge) -> i32 {
    host.timer_after(500, 1, 0);
    0
}

fn on_timer(host: &mut impl HostBridge, _: i32, _: i32) -> HookAction {
    let all = places(host, None).unwrap_or_default();
    let shop = places(host, Some("shop")).unwrap_or_default();
    let mut said = format!("{} {}", all.len(), shop.len());
    for place in &all {
        let word = match &place.spot {
            Spot::Box { min, max } => format!("{} to {}", min[0], max[0]),
            Spot::Point { yaw, .. } => format!("turned {yaw}"),
            Spot::Spawn { at, team, .. } => format!("{} for {team}", at[2]),
            Spot::Model { model, .. } => model.clone(),
        };
        said += &format!(", {} {word} [{}]", place.name, place.note);
    }
    host.storage_set("said", &said);
    let near = near(host).unwrap_or_else(|why| why);
    host.storage_set("near", &near);
    let did = change(host).unwrap_or_else(|why| why);
    host.storage_set("did", &did);
    HookAction::Continue
}

fn near(host: &mut impl HostBridge) -> Result<String, String> {
    let here = [10.0, 20.0, 36.0];
    let two = places_near(host, None, here, 2, Some(5.0))?;
    let start = places_near(host, Some("start"), here, 9, None)?;
    let there = place(host, two[1].id)?.is_some();
    let none = place(host, 12345)?.is_some() || places_revision(host)? == 0;
    let why = place_in_view(host, Player(0)).unwrap_err();
    if !why.contains("a player who is in the game") {
        return Err(why);
    }
    let names = [&two[0].name, &two[1].name, &start[0].name];
    Ok(format!("{} {}, {}, {there} {none}", names[0], names[1], names[2]))
}

fn change(host: &mut impl HostBridge) -> Result<String, String> {
    let gate = |top| Spot::Box {
        min: [0.0; 3],
        max: [8.0, 8.0, top],
    };
    let id = add_place(host, "door", &gate(8.0))?;
    note_place(host, id, "opens at noon")?;
    change_place(host, id, "gate", &gate(64.0))?;
    let spawn = Spot::Spawn {
        at: [1.0, 2.0, 36.0],
        yaw: 90.0,
        team: "t".into(),
    };
    add_place(host, "start", &spawn)?;
    let flag = places(host, Some("flag"))?[0].id;
    let gone = (remove_place(host, flag)?, remove_place(host, flag)?);
    let before = unsaved_places(host)?;
    save_places(host)?;
    let wrong = add_place(host, "two words", &gate(8.0)).is_err();
    let last = unsaved_places(host)?;
    Ok(format!("{} {} {before} {last} {wrong}", gone.0, gone.1))
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [],
    timer: on_timer,
}
