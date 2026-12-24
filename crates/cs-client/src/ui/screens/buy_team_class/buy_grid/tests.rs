use cs_game::buy::{
    ASSAULTSUIT_PRICE, DEFUSEKIT_PRICE, HELMET_PRICE, KEVLAR_PRICE, NVG_PRICE, SHIELDGUN_PRICE,
};
use cs_game::player::ArmorType;
use cs_game::weapons::info::{
    FLASHBANG_PRICE, HEGRENADE_PRICE, SMOKEGRENADE_PRICE, buy_alias_to_weapon_id, weapon_info,
};
use cs_local::{LocalGame, LocalOptions};

use super::*;

const SIZES: [[f32; 2]; 4] = [
    [1024.0, 768.0],
    [1280.0, 800.0],
    [1920.0, 1080.0],
    [2560.0, 1440.0],
];

fn render_ctx(is_ct: bool, money: i32, map_name: &str) -> BuyMenuRenderCtx<'_> {
    BuyMenuRenderCtx {
        vfs: None,
        loc: None,
        map_name,
        is_ct,
        allowed_keys: 0x3FF,
        can_cancel: true,
        money,
    }
}

/// An open buy menu with the keys and the mouse of a player.
struct Table {
    ctx: egui::Context,
    rt: VguiRuntime,
    menu: BuyClassTeamMenuUi,
    is_ct: bool,
    money: i32,
    map: &'static str,
    have: Belongings,
    text_menu: Option<u64>,
    has_keys: bool,
    look: BuyGridLook,
}

impl Table {
    fn new(is_ct: bool) -> Self {
        let mut menu = BuyClassTeamMenuUi::default();
        menu.open_kind(VguiMenuKind::Buy, is_ct);
        Self {
            ctx: egui::Context::default(),
            rt: VguiRuntime::new(),
            menu,
            is_ct,
            money: 16000,
            map: "de_dust2",
            have: Belongings::default(),
            text_menu: None,
            has_keys: true,
            look: BuyGridLook::from_cvars(&CVarRegistry::new_with_defaults()),
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Option<String> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let grid = BuyGridCtx {
            have: self.have,
            time_left: Some(42.0),
            sprites: None,
            text_menu: self.text_menu,
            has_keys: self.has_keys,
            look: self.look,
        };
        let b = render_ctx(self.is_ct, self.money, self.map);
        let (menu, rt) = (&mut self.menu, &mut self.rt);
        let mut sent = None;
        let mut out = self.ctx.run_ui(raw, |ui| {
            sent = sent
                .take()
                .or(menu.show_styled(ui.ctx(), rt, &b, Some(&grid)));
        });
        out.textures_delta.clear();
        sent
    }

    fn key(&mut self, key: Key) -> Option<String> {
        let sent = self.frame(vec![key_event(key, true)]);
        assert_eq!(self.frame(vec![key_event(key, false)]), None);
        sent
    }

    fn click(&mut self, pos: Pos2) -> Option<String> {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(self.frame(vec![egui::Event::PointerMoved(pos)]), None);
        assert_eq!(self.frame(vec![button(true)]), None);
        self.frame(vec![button(false)])
    }

    fn tiles(&self) -> Tiles {
        tiles(&render_ctx(self.is_ct, self.money, self.map), &self.have)
    }

    fn state(&self, command: &str) -> State {
        let tiles = self.tiles();
        let mut all = tiles.iter().flatten();
        all.find(|t| t.item.command == command).expect("tile").state
    }
}

fn key_event(key: Key, pressed: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn digit(n: usize) -> Key {
    [
        Key::Num0,
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ][n]
}

fn layout() -> Layout {
    Layout::new(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)))
}

fn owned(weapons: &[u8]) -> u32 {
    weapons.iter().map(|id| 1 << id).sum()
}

fn play(game: &mut LocalGame, frames: usize) {
    for _ in 0..frames {
        let cmd = cs_proto48::delta::GoldSrcUserCmd {
            msec: 10,
            ..Default::default()
        };
        game.connection_mut().queue_cmd(cmd);
        game.step();
    }
}

#[test]
fn prices_and_clips_are_those_of_the_game() {
    for (i, column) in COLUMNS.iter().enumerate() {
        for item in column.items {
            let name = item.command;
            let price = match name {
                "vest" => KEVLAR_PRICE,
                "vesthelm" => ASSAULTSUIT_PRICE,
                "defuser" => DEFUSEKIT_PRICE,
                "nvgs" => NVG_PRICE,
                "shield" => SHIELDGUN_PRICE,
                "flash" => FLASHBANG_PRICE,
                "hegren" => HEGRENADE_PRICE,
                "sgren" => SMOKEGRENADE_PRICE,
                PRIMARY_AMMO | PISTOL_AMMO => 0,
                _ => {
                    let id = buy_alias_to_weapon_id(name).expect("weapon alias");
                    assert_eq!(id as i32, i32::from(item.weapon), "{name}");
                    let info = weapon_info(id).expect("weapon");
                    let clip = (i32::from(item.clip.0), item.clip.1);
                    assert_eq!(clip, (info.buy_clip_size, info.clip_cost), "{name}");
                    assert!(matches!(i, 1..=3), "{name}");
                    info.cost
                }
            };
            assert_eq!(item.price, price, "{name}");
        }
    }
}

/// Every tile is bought once from the real game: it takes the money of the tile, so the command,
/// the team and the price are right.
#[test]
fn the_game_sells_every_tile_to_the_team_that_sees_it() {
    let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
    for is_ct in [false, true] {
        let map = cs_assets::demo_pack::DEMO_MAP_NAME;
        let mut game = LocalGame::start_boxed(&vfs, map, &LocalOptions::repeatable()).unwrap();
        for line in ["mp_buy_anywhere 1", "mp_freezetime 0", "bot_quota 0"] {
            game.console(line);
        }
        let slot = usize::from(game.connection().player_slot().expect("slot"));
        let team = if is_ct { "jointeam 2" } else { "jointeam 1" };
        // Joining goes on with the commands of the player.
        play(&mut game, 100);
        game.connection_mut().send_stringcmd(team);
        play(&mut game, 20);
        game.connection_mut().send_stringcmd("joinclass 1");
        play(&mut game, 600);

        let commands: Vec<_> = tiles(&render_ctx(is_ct, 16000, map), &Belongings::default())
            .iter()
            .flatten()
            .map(|t| (t.item.command, t.item.price, t.item.is_ammo()))
            .collect();
        assert_eq!(commands.len(), if is_ct { 28 } else { 26 });
        // Backwards, because the pistol a player starts with is not sold again.
        for (command, price, is_ammo) in commands.into_iter().rev() {
            // The map has no bomb site, and ammo has no price of its own.
            if is_ammo || command == "defuser" {
                continue;
            }
            let p = game.cs_game_mut().state_mut().players[slot].as_mut();
            let p = p.expect("player");
            assert!(p.alive, "{command}");
            p.money = 16000;
            p.armor = 0.0;
            p.kevlar = ArmorType::None;
            game.connection_mut().send_stringcmd(command);
            play(&mut game, 10);
            let p = game.cs_game().state().players[slot].as_ref().unwrap();
            assert_eq!(16000 - p.money, price, "{command} is_ct={is_ct}");
        }
    }
}

#[test]
fn a_column_and_a_number_buy_exactly_the_tile() {
    for is_ct in [false, true] {
        let mut table = Table::new(is_ct);
        table.have.weapons = owned(&[28, 17]);
        let tiles = table.tiles();
        for (c, column) in tiles.iter().enumerate() {
            assert!((1..=Layout::MOST_ROWS).contains(&column.len()));
            for (row, tile) in column.iter().enumerate() {
                assert_eq!(table.key(digit(c + 1)), None);
                let sent = table.key(digit(row + 1));
                assert_eq!(sent.as_deref(), Some(tile.item.command));
                assert!(table.menu.is_open());
                assert_eq!(table.menu.grid.column, None, "the next number is a column");
            }
            // A number without an item does nothing.
            assert_eq!(table.key(digit(c + 1)), None);
            assert_eq!(table.key(digit(column.len() + 1)), None);
            assert_eq!(table.key(Key::Num0), None);
        }
        assert!(table.menu.is_open());
    }
}

#[test]
fn what_is_typed_into_the_console_buys_nothing() {
    let mut table = Table::new(true);
    table.has_keys = false;
    for key in [digit(2), digit(1), Key::A, Key::R, Key::Enter, digit(0)] {
        assert_eq!(table.key(key), None);
    }
    assert!(table.menu.is_open());
    assert_eq!(table.menu.grid.column, None);
}

#[test]
fn a_click_buys_the_tile_and_the_menu_stays() {
    let mut table = Table::new(true);
    let layout = layout();
    let tiles = table.tiles();
    for (c, column) in tiles.iter().enumerate() {
        for (row, tile) in column.iter().enumerate() {
            let sent = table.click(layout.tile(c, row).center());
            let ammo = tile.item.is_ammo();
            assert_eq!(sent.as_deref(), (!ammo).then_some(tile.item.command));
            assert!(table.menu.is_open());
        }
    }
    let [auto, again, cancel] = button_rects(&layout);
    assert_eq!(table.click(auto.center()).as_deref(), Some("autobuy"));
    assert_eq!(table.click(again.center()).as_deref(), Some("rebuy"));
    assert!(table.menu.is_open());
    assert_eq!(table.click(cancel.center()), None);
    assert!(!table.menu.is_open());
}

#[test]
fn a_held_key_does_not_buy() {
    let mut table = Table::new(false);
    for _ in 0..5 {
        assert_eq!(table.frame(vec![key_event(Key::Num4, true)]), None);
    }
    assert_eq!(table.menu.grid.column, Some(3));
}

#[test]
fn zero_goes_one_step_back_and_then_closes() {
    let mut table = Table::new(true);
    table.key(Key::Num4);
    table.key(Key::Num0);
    assert!(table.menu.is_open());
    // The number is a column again, not a rifle.
    assert_eq!(table.key(Key::Num2), None);
    assert_eq!(table.menu.grid.column, Some(1));
    table.key(Key::Num0);
    table.key(Key::Num0);
    assert!(!table.menu.is_open());
    // The next opening does not remember the column.
    table.menu.open_kind(VguiMenuKind::Buy, true);
    table.key(Key::Num2);
    table.menu.close();
    table.menu.open_kind(VguiMenuKind::Buy, true);
    assert_eq!(table.key(Key::Num2), None);
}

#[test]
fn the_arrows_move_and_enter_buys() {
    let mut table = Table::new(false);
    table.key(Key::ArrowRight);
    assert_eq!(table.key(Key::Enter).as_deref(), Some("vest"));
    for key in [Key::ArrowRight, Key::ArrowDown, Key::ArrowDown] {
        assert_eq!(table.key(key), None);
    }
    assert_eq!(table.key(Key::Enter).as_deref(), Some("p228"));
    assert_eq!(table.key(Key::ArrowLeft), None);
    assert_eq!(table.key(Key::ArrowLeft), None);
    assert_eq!(table.key(Key::Enter).as_deref(), Some("sgren"));
    // Enter without a choice buys nothing.
    let mut table = Table::new(false);
    assert_eq!(table.key(Key::Enter), None);
    table.key(Key::Num2);
    assert_eq!(table.key(Key::Enter), None);
}

#[test]
fn letters_buy_only_before_a_column_is_chosen() {
    let mut table = Table::new(true);
    assert_eq!(table.key(Key::A).as_deref(), Some("autobuy"));
    assert_eq!(table.key(Key::R).as_deref(), Some("rebuy"));
    table.key(Key::Num2);
    assert_eq!(table.key(Key::A), None);
    assert_eq!(table.key(Key::R), None);
}

#[test]
fn too_little_money_and_the_map_forbid_the_purchase() {
    let mut table = Table::new(false);
    table.money = 2400;
    table.key(Key::Num4);
    assert_eq!(table.key(Key::Num2), None, "the AK-47 costs 2500");
    assert_eq!(table.key(Key::Num1).as_deref(), Some("galil"));
    let ak47 = layout().tile(3, 1).center();
    assert_eq!(table.click(ak47), None);
    assert_eq!(table.state("ak47"), State::TooExpensive);

    table.money = 16000;
    table.map = "as_oilrig";
    for (command, state) in [
        ("m3", State::Forbidden),
        ("mp5", State::Forbidden),
        ("ump45", State::Ready),
        ("awp", State::Ready),
        ("g3sg1", State::Forbidden),
    ] {
        assert_eq!(table.state(command), state, "{command}");
    }
    table.key(Key::Num4);
    assert_eq!(table.key(Key::Num3), None, "no scout on as_ maps");
    table.is_ct = true;
    assert_eq!(table.state("awp"), State::Forbidden);
    assert_eq!(table.state("m3"), State::Ready);
    assert_eq!(table.state("defuser"), State::Forbidden);
    table.map = "de_dust2";
    assert_eq!(table.state("defuser"), State::Ready);
}

#[test]
fn owned_things_are_marked_and_ammo_belongs_to_the_gun() {
    let mut hud = HudState::default();
    for (id, kind, most, reserve) in [(28u8, 2u8, 90u8, 40u8), (17, 10, 120, 120), (25, 11, 2, 1)] {
        hud.ammo.insert(kind, reserve);
        hud.weapons.insert(
            id,
            cs_clientcore::hud::WeaponInfo {
                name: String::new(),
                ammo1_type: kind,
                ammo1_max: most,
                ammo2_type: 255,
                ammo2_max: 255,
                slot: 0,
                position: 0,
                weapon_id: id,
                flags: 0,
            },
        );
    }
    hud.armor = 100;
    hud.item_status = 1;
    let mut table = Table::new(false);
    table.have = Belongings::new(&hud, owned(&[28, 17, 25]), false);
    let tiles = table.tiles();
    let marked = tiles.iter().flatten().filter(|t| t.owned);
    let find = |command: &str| {
        let mut all = tiles.iter().flatten();
        all.find(|t| t.item.command == command).unwrap()
    };
    let names: Vec<_> = marked.map(|t| t.item.command).collect();
    assert_eq!(names, ["vest", "nvgs", "secammo", "glock", "ak47", "flash"]);
    // 50 rounds are two clips of 30 for 80 each.
    assert_eq!(find(PRIMARY_AMMO).price, Some(160));
    assert_eq!(find(PISTOL_AMMO).price, None);
    assert_eq!(find("vesthelm").price, Some(HELMET_PRICE));

    hud.armor = 40;
    hud.armor_type = 1;
    table.have = Belongings::new(&hud, 0, true);
    let tiles = table.tiles();
    let vesthelm = tiles[0].iter().find(|t| t.item.command == "vesthelm");
    assert_eq!(vesthelm.unwrap().price, Some(KEVLAR_PRICE));
    assert_eq!(table.state(PRIMARY_AMMO), State::Forbidden);
}

#[test]
fn the_page_of_the_server_chooses_the_column() {
    for (kind, column) in [
        (VguiMenuKind::Buy, None),
        (VguiMenuKind::BuyPistols, Some(1)),
        (VguiMenuKind::BuyShotguns, Some(2)),
        (VguiMenuKind::BuySubMachineguns, Some(2)),
        (VguiMenuKind::BuyMachineguns, Some(2)),
        (VguiMenuKind::BuyRifles, Some(3)),
        (VguiMenuKind::BuyEquipment, Some(0)),
    ] {
        for is_ct in [false, true] {
            let mut table = Table::new(is_ct);
            table.frame(Vec::new());
            // `buyequip` comes while the menu is open.
            table.menu.open_kind(kind, is_ct);
            table.frame(Vec::new());
            assert_eq!(table.menu.grid.column, column, "{kind:?}");
        }
    }
}

#[test]
fn what_closes_the_original_closes_the_grid() {
    let mut table = Table::new(true);
    table.key(Key::Num4);
    let mut hud = HudState {
        buy_closed: true,
        ..HudState::default()
    };
    assert!(table.menu.apply_buy_close(&mut hud));
    assert_eq!(table.frame(vec![key_event(Key::Num1, true)]), None);
    assert!(!table.menu.is_open());
}

#[test]
fn a_menu_of_a_plugin_takes_the_place_and_its_numbers_buy_nothing() {
    let mut table = Table::new(true);
    table.key(Key::Num4);
    table.text_menu = Some(1);
    assert_eq!(table.frame(vec![key_event(Key::Num1, true)]), None);
    assert!(!table.menu.is_open());
    // One that was there before the player pressed the key lets the menu open.
    let mut table = Table::new(true);
    table.text_menu = Some(1);
    table.key(Key::Num4);
    assert_eq!(table.key(Key::Num1).as_deref(), Some("famas"));
    table.key(Key::Num4);
    // But the numbers are for the next one the plugin shows.
    table.text_menu = Some(2);
    assert_eq!(table.frame(vec![key_event(Key::Num1, true)]), None);
    assert!(!table.menu.is_open());
}

#[test]
fn only_the_buying_keys_go_on_working() {
    assert_eq!(grid_bind(" BUY "), Some(GridBind::Close));
    assert_eq!(grid_bind("buyequip"), Some(GridBind::Equipment));
    for command in ["buyammo1", "buyammo2", "autobuy", "rebuy"] {
        assert_eq!(grid_bind(command), Some(GridBind::Run), "{command}");
    }
    for command in ["+moveleft", "m4a1", "lastinv", "drop", "+reload"] {
        assert_eq!(grid_bind(command), None, "{command}");
    }
}

/// With `cl_buymenu_style 0` the entry the game calls paints and sends what `show` does.
#[test]
fn the_original_style_is_untouched() {
    let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
    let loc = LocalizationTable::load(&vfs);
    let run = |styled: bool, kind: VguiMenuKind| {
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::new();
        let mut menu = BuyClassTeamMenuUi::default();
        menu.open_kind(kind, true);
        let mut log = Vec::new();
        for key in [Key::ArrowDown, Key::Num8, Key::Num1, Key::Num2, Key::Num0] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                events: vec![
                    egui::Event::PointerMoved(Pos2::new(400.0, 300.0)),
                    key_event(key, true),
                ],
                ..Default::default()
            };
            let b = BuyMenuRenderCtx {
                vfs: Some(&vfs),
                loc: Some(&loc),
                ..render_ctx(true, 900, "de_dust2")
            };
            let mut sent = Vec::new();
            let mut out = ctx.run_ui(raw, |ui| {
                sent.push(if styled {
                    menu.show_styled(ui.ctx(), &mut rt, &b, None)
                } else {
                    menu.show(ui.ctx(), &mut rt, &b)
                });
            });
            out.textures_delta.clear();
            log.push(format!("{sent:?} {:?} {:?}", menu.active_res, out.shapes));
        }
        log
    };
    for kind in [
        VguiMenuKind::Buy,
        VguiMenuKind::BuyEquipment,
        VguiMenuKind::Team,
        VguiMenuKind::ClassCt,
    ] {
        let original = run(false, kind);
        assert!(original.iter().any(|frame| frame.len() > 1000), "{kind:?}");
        assert!(run(true, kind) == original, "{kind:?}");
    }
}

#[test]
fn the_team_menu_stays_the_original_with_the_grid_on() {
    let mut table = Table::new(true);
    table.menu.open_kind_fresh(VguiMenuKind::Team, true);
    table.frame(Vec::new());
    assert!(table.menu.grid.page.is_none(), "the grid did not draw");
}

#[test]
fn nothing_overlaps_at_any_size() {
    for [w, h] in SIZES {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
        let layout = Layout::new(screen);
        assert!(screen.contains_rect(layout.panel), "{w}x{h}");
        let mut places = vec![layout.title, layout.side];
        for c in 0..COLUMNS.len() {
            places.push(layout.header(c));
            places.extend((0..Layout::MOST_ROWS).map(|row| layout.tile(c, row)));
        }
        for (i, a) in places.iter().enumerate() {
            assert!(layout.panel.contains_rect(*a), "{w}x{h} {i}");
            for b in &places[i + 1..] {
                assert!(!a.intersect(*b).is_positive(), "{w}x{h} {a:?} {b:?}");
            }
        }
        for button in button_rects(&layout) {
            assert!(layout.side.contains_rect(button), "{w}x{h}");
        }
    }
}

/// Reads the menus of a real game folder: the same items, commands, prices and marks.
#[test]
fn the_items_are_those_of_the_original_menus() {
    let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
        eprintln!("SKIPPED: no game directory (set CS16_GAMEDIR)");
        return;
    };
    let columns: [&[VguiMenuKind]; 3] = [
        &[VguiMenuKind::BuyPistols],
        &[
            VguiMenuKind::BuyShotguns,
            VguiMenuKind::BuySubMachineguns,
            VguiMenuKind::BuyMachineguns,
        ],
        &[VguiMenuKind::BuyRifles],
    ];
    let row = |n: &VguiLayoutNode| {
        let cost = n.cost.unwrap_or(0) as i32;
        (
            n.command.clone(),
            n.field_name.clone(),
            cost,
            n.as_restrict,
            n.de_useonly,
        )
    };
    for is_ct in [false, true] {
        let team = usize::from(is_ct);
        let read = |kinds: &[VguiMenuKind]| {
            let mut rows = Vec::new();
            for kind in kinds {
                let mut rt = VguiRuntime::new();
                let path = kind.res_path(is_ct);
                rt.load_res(&vfs, path);
                let vp = [0.0, 0.0, 640.0, 480.0];
                let nodes = rt.compute_layout_mode(path, vp, VguiCoordMode::Proportional640, None);
                let items = nodes.iter().filter(|n| n.cost.is_some());
                rows.extend(items.map(row));
            }
            rows
        };
        let ours = |column: usize| -> Vec<_> {
            let own = COLUMNS[column].items.iter().filter(|i| i.teams[team]);
            own.filter(|i| !i.is_ammo())
                .map(|i| {
                    let (command, art) = (i.command.to_string(), i.art.to_string());
                    (command, art, i.price, i.not_on_as[team], i.only_on_de)
                })
                .collect()
        };
        for (i, kinds) in columns.iter().enumerate() {
            let lower = |rows: Vec<(String, String, i32, bool, bool)>| -> Vec<_> {
                rows.into_iter()
                    .map(|r| (r.0, r.1.to_ascii_lowercase(), r.2, r.3, r.4))
                    .collect()
            };
            assert_eq!(lower(read(kinds)), ours(i + 1), "column {}", i + 1);
        }
        let mut equipment = read(&[VguiMenuKind::BuyEquipment]);
        let mut own = [ours(0), ours(4)].concat();
        equipment.sort();
        own.sort();
        assert_eq!(equipment, own);
    }
}

/// The game files with one picture, a bright square on black.
fn one_picture() -> Vfs {
    let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 32, 0, 32, 0, 32, 8];
    for i in 0..32 * 32 {
        let lit = (8..24).contains(&(i % 32)) && (8..24).contains(&(i / 32));
        let [light, alpha] = if lit { [200, 255] } else { [0, 0] };
        tga.extend([light, light, light, alpha]);
    }
    Vfs::from_memory([("gfx/vgui/kevlar.tga".to_string(), tga)])
}

/// The colours of everything the grid draws with the cvars in `set`, in the order it is drawn.
fn colors(set: &[(&str, &str)]) -> Vec<Color32> {
    colors_with(set, None)
}

fn colors_with(set: &[(&str, &str)], marked: Option<usize>) -> Vec<Color32> {
    let vfs = one_picture();
    let mut cvars = CVarRegistry::new_with_defaults();
    for (cvar, value) in set {
        cvars.set(cvar, *value);
    }
    let mut table = Table::new(true);
    table.menu.open_kind(VguiMenuKind::BuyEquipment, true);
    let before = table.rt.client_scheme.colors.clone();
    let grid = BuyGridCtx {
        have: Belongings::default(),
        time_left: Some(42.0),
        sprites: None,
        text_menu: None,
        has_keys: true,
        look: BuyGridLook::from_cvars(&cvars),
    };
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
        ..Default::default()
    };
    // Enough for the kevlar and not for the helmet.
    let b = BuyMenuRenderCtx {
        vfs: Some(&vfs),
        ..render_ctx(true, 700, "cs_office")
    };
    let (menu, rt) = (&mut table.menu, &mut table.rt);
    if marked.is_some() {
        // The first picture chooses the column and no item.
        let mut first = table.ctx.run_ui(raw.clone(), |ui| {
            menu.show_styled(ui.ctx(), rt, &b, Some(&grid));
        });
        first.textures_delta.clear();
        menu.grid.row = marked;
    }
    let mut out = table.ctx.run_ui(raw, |ui| {
        menu.show_styled(ui.ctx(), rt, &b, Some(&grid));
    });
    out.textures_delta.clear();
    assert_eq!(
        table.rt.client_scheme.colors, before,
        "the scheme is as it was"
    );
    let color = |s: &egui::epaint::ClippedShape| match &s.shape {
        egui::Shape::Rect(r) if r.stroke.width > 0.0 => r.stroke.color,
        egui::Shape::Rect(r) => r.fill,
        egui::Shape::Mesh(mesh) => mesh.vertices[0].color,
        egui::Shape::Noop => Color32::TRANSPARENT,
        other => panic!("{other:?}"),
    };
    out.shapes.iter().map(color).collect()
}

#[test]
fn the_grid_has_the_colour_of_the_hud() {
    let amber = |c: Color32| c.r() > 9 && c.b() == 0 && c.g() < c.r() && c.g() > c.r() / 2;
    let original = colors(&[]);
    assert!(original.iter().filter(|c| amber(**c)).count() > 60);
    assert_eq!(colors(&[("cl_hud_color", "99")]), original);
    for value in ["1", "3", "8", "11", "12"] {
        let colored = colors(&[("cl_hud_color", value), ("cl_hud_color_b", "255")]);
        assert_eq!(colored.len(), original.len());
        for (before, after) in original.iter().zip(&colored) {
            if amber(*before) {
                assert!(!amber(*after), "{value}: {before:?} {after:?}");
                assert_eq!(before.a(), after.a());
            } else {
                assert_eq!(before, after, "{value}");
            }
        }
    }
}

#[test]
fn a_marked_item_that_is_forbidden_can_be_read() {
    // The defuser on a map without a bomb.
    let kit = Some(2);
    let blue = Shades::of(Color32::from_rgb(0, 0, 200)).disabled;
    let own = [
        ("cl_hud_color", "12"),
        ("cl_hud_color_r", "0"),
        ("cl_hud_color_g", "0"),
        ("cl_hud_color_b", "200"),
    ];
    let dark = |set: &[(&str, &str)], disabled, marked| {
        let colors = colors_with(set, marked);
        colors.iter().filter(|c| **c == disabled).count()
    };
    let amber = Color32::from_rgb(80, 48, 0);
    assert!(dark(&[], amber, None) > 0);
    assert_eq!(dark(&[], amber, None), dark(&[], amber, kit));
    // The others that are forbidden stay dark.
    assert!(dark(&own, blue, None) > dark(&own, blue, kit));
}

#[test]
fn the_pictures_and_the_ground_are_a_choice() {
    // The picture beside the facts has its own colours, with `cl_buymenu_icons 0` the tile too.
    let own = |set: &[(&str, &str)]| {
        let colors = colors(set);
        colors.iter().filter(|c| **c == Color32::WHITE).count()
    };
    assert_eq!(own(&[]), 1);
    assert_eq!(own(&[("cl_buymenu_icons", "0")]), 2);
    let ground = Color32::from_black_alpha;
    // `ViewportBG` of the game.
    assert_eq!(colors(&[])[0], ground(200));
    for (alpha, seen) in [("0", 0), ("0.5", 128), ("1", 255), ("7", 255), ("-1", 0)] {
        let set = [("cl_buymenu_background_alpha", alpha)];
        assert_eq!(colors(&set)[0], ground(seen), "{alpha}");
    }
}
