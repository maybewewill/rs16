//! The optional buy menu in the manner of CS2 (`cl_buymenu_style 1`): every category side by side
//! in the look of the original panels. It only sends the buy commands the original menu sends.

use std::hash::{DefaultHasher, Hash, Hasher};

use cs_clientcore::hud::{HudState, MenuState};
use cs_cvar::CVarRegistry;

use super::*;
use crate::ui::hud::HudSprites;
use crate::ui::hud_color::{HudColor, Shades};

mod icons;

const PRIMARY_AMMO: &str = "primammo";
const PISTOL_AMMO: &str = "secammo";
const PISTOLS: usize = 1;
const SMGS: usize = 2;
const RIFLES: usize = 3;

/// Something the menu sells.
struct Item {
    /// The command that buys it.
    command: &'static str,
    /// `classes/<art>.res` and `gfx/vgui/<art>.tga`.
    art: &'static str,
    token: &'static str,
    /// The name when the game files have no text for the token.
    name: &'static str,
    price: i32,
    /// Its weapon id, 0 for what is no weapon.
    weapon: u8,
    /// Rounds and price of a clip.
    clip: (u8, i32),
    /// Whether the terrorists and the counter-terrorists can buy it.
    teams: [bool; 2],
    /// `as_restrict` in the menu files of the two teams.
    not_on_as: [bool; 2],
    /// `de_useonly`.
    only_on_de: bool,
}

const fn item(
    command: &'static str,
    art: &'static str,
    token: &'static str,
    name: &'static str,
    price: i32,
) -> Item {
    Item {
        command,
        art,
        token,
        name,
        price,
        weapon: 0,
        clip: (0, 0),
        teams: [true, true],
        not_on_as: [false, false],
        only_on_de: false,
    }
}

impl Item {
    const fn weapon(mut self, id: u8, rounds: u8, clip_price: i32) -> Self {
        self.weapon = id;
        self.clip = (rounds, clip_price);
        self
    }

    const fn t(mut self) -> Self {
        self.teams = [true, false];
        self
    }

    const fn ct(mut self) -> Self {
        self.teams = [false, true];
        self
    }

    const fn not_on_as(mut self, t: bool, ct: bool) -> Self {
        self.not_on_as = [t, ct];
        self
    }

    const fn only_on_de(mut self) -> Self {
        self.only_on_de = true;
        self
    }

    fn is_ammo(&self) -> bool {
        matches!(self.command, PRIMARY_AMMO | PISTOL_AMMO)
    }
}

struct Column {
    token: &'static str,
    name: &'static str,
    items: &'static [Item],
}

/// The columns in the order of CS2, the items in the order of the original menus.
static COLUMNS: [Column; 5] = [
    Column {
        token: "#Cstrike_BuyPresetWizardEquipment",
        name: "EQUIPMENT",
        items: &[
            item("vest", "kevlar", "#Cstrike_Kevlar", "KEVLAR", 650),
            item(
                "vesthelm",
                "kevlar_helmet",
                "#Cstrike_Kevlar_Helmet",
                "KEVLAR+HELMET",
                1000,
            ),
            item("defuser", "defuser", "#Cstrike_Defuser", "DEFUSAL KIT", 200)
                .ct()
                .only_on_de(),
            item(
                "nvgs",
                "nightvision",
                "#Cstrike_NightVision_Button_CT",
                "NIGHTVISION",
                1250,
            ),
            item(
                "shield",
                "shield",
                "#Cstrike_Shield",
                "TACTICAL SHIELD",
                2200,
            )
            .ct(),
            item(
                PRIMARY_AMMO,
                "primaryammo",
                "#Cstrike_Prim_Ammo",
                "PRIMARY AMMO",
                0,
            ),
            item(
                PISTOL_AMMO,
                "secammo",
                "#Cstrike_Sec_Ammo",
                "SECONDARY AMMO",
                0,
            ),
        ],
    },
    Column {
        token: "#Cstrike_Pistols",
        name: "PISTOLS",
        items: &[
            item(
                "glock",
                "glock18",
                "#Cstrike_Glock18",
                "9X19MM SIDEARM",
                400,
            )
            .weapon(17, 30, 20),
            item("usp", "usp45", "#Cstrike_USP45", "K&M .45 TACTICAL", 500).weapon(16, 12, 25),
            item("p228", "p228", "#Cstrike_P228", "228 COMPACT", 600).weapon(1, 13, 50),
            item(
                "deagle",
                "deserteagle",
                "#Cstrike_DesertEagle",
                "NIGHT HAWK .50C",
                650,
            )
            .weapon(26, 7, 40),
            item(
                "elites",
                "elites",
                "#Cstrike_Elites",
                ".40 DUAL ELITES",
                800,
            )
            .weapon(10, 30, 20)
            .t(),
            item(
                "fn57",
                "fiveseven",
                "#Cstrike_FiveSeven",
                "ES FIVE-SEVEN",
                750,
            )
            .weapon(11, 50, 50)
            .ct(),
        ],
    },
    Column {
        token: "",
        name: "MID-TIER",
        items: &[
            item("m3", "m3", "#Cstrike_m3", "LEONE 12 GAUGE SUPER", 1700)
                .weapon(21, 8, 65)
                .not_on_as(true, false),
            item(
                "xm1014",
                "xm1014",
                "#Cstrike_xm1014",
                "LEONE YG1265 AUTO SHOTGUN",
                3000,
            )
            .weapon(5, 8, 65)
            .not_on_as(true, false),
            item("mac10", "mac10", "#Cstrike_MAC10", "INGRAM MAC-10", 1400)
                .weapon(7, 12, 25)
                .t(),
            item("tmp", "tmp", "#Cstrike_Tmp", "SCHMIDT MACHINE PISTOL", 1250)
                .weapon(23, 30, 20)
                .ct(),
            item("mp5", "mp5", "#Cstrike_MP5", "K&M SUB-MACHINE GUN", 1500)
                .weapon(19, 30, 20)
                .not_on_as(true, false),
            item("ump45", "ump45", "#Cstrike_UMP45", "K&M UMP45", 1700).weapon(12, 12, 25),
            item("p90", "p90", "#Cstrike_P90", "ES C90", 2350)
                .weapon(30, 50, 50)
                .not_on_as(true, false),
            item("m249", "m249", "#Cstrike_M249", "M249", 5750)
                .weapon(20, 30, 60)
                .not_on_as(true, false),
        ],
    },
    Column {
        token: "#Cstrike_Rifles",
        name: "RIFLES",
        items: &[
            item("galil", "galil", "#Cstrike_Galil", "IDF DEFENDER", 2000)
                .weapon(14, 30, 60)
                .t(),
            item("ak47", "ak47", "#Cstrike_AK47", "CV-47", 2500)
                .weapon(28, 30, 80)
                .t(),
            item("famas", "famas", "#Cstrike_Famas", "CLARION 5.56", 2250)
                .weapon(15, 30, 60)
                .ct(),
            item("scout", "scout", "#Cstrike_Scout_CT", "SCHMIDT SCOUT", 2750)
                .weapon(3, 30, 80)
                .not_on_as(true, true),
            item(
                "m4a1",
                "m4a1",
                "#Cstrike_M4A1",
                "MAVERICK M4A1 CARBINE",
                3100,
            )
            .weapon(22, 30, 60)
            .ct(),
            item("aug", "aug", "#Cstrike_Aug", "BULLPUP", 3500)
                .weapon(8, 30, 60)
                .ct(),
            item("sg552", "sg552", "#Cstrike_SG552", "KRIEG 552", 3500)
                .weapon(27, 30, 60)
                .t()
                .not_on_as(true, false),
            item(
                "sg550",
                "sg550",
                "#Cstrike_SG550",
                "KRIEG 550 COMMANDO",
                4200,
            )
            .weapon(13, 30, 60)
            .ct(),
            item("awp", "awp", "#Cstrike_AWP_CT", "MAGNUM SNIPER RIFLE", 4750)
                .weapon(18, 10, 125)
                .not_on_as(false, true),
            item("g3sg1", "g3sg1", "#Cstrike_G3SG1", "D3/AU-1", 5000)
                .weapon(24, 30, 80)
                .t()
                .not_on_as(true, false),
        ],
    },
    Column {
        token: "#Cstrike_BuyPresetWizardGrenades",
        name: "GRENADES",
        items: &[
            item("flash", "flashbang", "#Cstrike_Flashbang", "FLASHBANG", 200).weapon(25, 0, 0),
            item(
                "hegren",
                "hegrenade",
                "#Cstrike_HE_Grenade",
                "HE GRENADE",
                300,
            )
            .weapon(4, 0, 0),
            item(
                "sgren",
                "smokegrenade",
                "#Cstrike_Smoke_Grenade",
                "SMOKE GRENADE",
                300,
            )
            .weapon(9, 0, 0),
        ],
    },
];

/// What the server told of the player's things.
#[derive(Debug, Clone, Copy, Default)]
pub struct Belongings {
    /// A bit for each weapon id.
    weapons: u32,
    armor: i16,
    helmet: bool,
    night_vision: bool,
    defuser: bool,
    shield: bool,
    /// Reserve and most of the ammo of each weapon id.
    ammo: [(u8, u8); 32],
}

impl Belongings {
    pub fn new(hud: &HudState, weapons: u32, shield: bool) -> Self {
        let mut ammo = [(0, 0); 32];
        for (id, w) in &hud.weapons {
            if let Some(slot) = ammo.get_mut(usize::from(*id)) {
                let reserve = hud.ammo.get(&w.ammo1_type).copied().unwrap_or(0);
                *slot = (reserve, w.ammo1_max);
            }
        }
        Self {
            weapons,
            armor: hud.armor,
            helmet: hud.armor > 0 && hud.armor_type == 1,
            night_vision: hud.item_status & 1 != 0,
            defuser: hud.item_status & 2 != 0,
            shield,
            ammo,
        }
    }

    fn has_weapon(&self, id: u8) -> bool {
        id != 0 && self.weapons & (1 << id) != 0
    }

    /// The gun that `primammo` or `secammo` buys for.
    fn gun(&self, pistol: bool) -> Option<&'static Item> {
        COLUMNS
            .iter()
            .enumerate()
            .filter(|(i, _)| (*i == PISTOLS) == pistol)
            .flat_map(|(_, column)| column.items)
            .find(|i| i.clip.0 > 0 && self.has_weapon(i.weapon))
    }
}

/// A number for a text menu of the server, another one for another menu.
pub fn text_menu_number(menu: Option<&MenuState>) -> Option<u64> {
    let menu = menu?;
    let mut hasher = DefaultHasher::new();
    (menu.keys, &menu.text).hash(&mut hasher);
    Some(hasher.finish())
}

/// What the menu needs beside [`BuyMenuRenderCtx`].
pub struct BuyGridCtx<'a> {
    pub have: Belongings,
    /// Seconds the server still sells, `None` where the client cannot know it.
    pub time_left: Option<f32>,
    pub sprites: Option<&'a HudSprites>,
    /// The text menu the server shows, see [`text_menu_number`].
    pub text_menu: Option<u64>,
    /// Nothing over the menu, like the console, is typed into.
    pub has_keys: bool,
    pub look: BuyGridLook,
}

/// The settings of the player for the look of the menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuyGridLook {
    pub color: HudColor,
    /// `cl_buymenu_icons`: flat icons instead of the pictures of the original menu.
    pub icons: bool,
    /// `cl_buymenu_background_alpha`: the opacity of the ground.
    pub background: f32,
}

impl BuyGridLook {
    pub fn from_cvars(cvars: &CVarRegistry) -> Self {
        Self {
            color: HudColor::from_cvars(cvars),
            icons: cvars.get_bool("cl_buymenu_icons"),
            background: cvars.get_f32("cl_buymenu_background_alpha").clamp(0.0, 1.0),
        }
    }
}

/// The amber colours of the scheme the menu is drawn with, by the names the scheme keeps, and what
/// takes their place.
type SchemeColor = (&'static str, [u8; 4], fn(&Shades) -> Color32);
const SCHEME_COLORS: [SchemeColor; 8] = [
    ("controltext", [255, 176, 0, 255], |s| s.text),
    ("titletext", [255, 174, 0, 255], |s| s.text),
    ("titleicon", [255, 174, 0, 255], |s| s.text),
    ("labeldimtext", [255, 176, 0, 164], |s| s.text),
    ("selectionbg", [255, 176, 0, 100], |s| s.text),
    ("dimlisttext", [188, 112, 0, 255], |s| s.dim),
    ("borderbright", [188, 112, 0, 128], |s| s.dim),
    ("disabledtext1", [80, 48, 0, 255], |s| s.disabled),
];

/// What a key bound to a command does while the grid is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridBind {
    Close,
    /// The page of equipment opens in the same menu.
    Equipment,
    Run,
}

/// The buying keys go on working in the grid; other bound keys rest as in every menu.
pub fn grid_bind(command: &str) -> Option<GridBind> {
    match command.trim().to_ascii_lowercase().as_str() {
        "buy" => Some(GridBind::Close),
        "buyequip" => Some(GridBind::Equipment),
        "buyammo1" | "buyammo2" | "autobuy" | "rebuy" => Some(GridBind::Run),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    TooExpensive,
    /// The map forbids it, or there is no gun for the ammo.
    Forbidden,
}

/// An item as it stands for this player now.
struct Tile {
    item: &'static Item,
    price: Option<i32>,
    state: State,
    owned: bool,
    /// The weapon id whose ammo it is.
    gun: Option<u8>,
}

type Tiles = [Vec<Tile>; COLUMNS.len()];

fn tiles(b: &BuyMenuRenderCtx<'_>, have: &Belongings) -> Tiles {
    let team = usize::from(b.is_ct);
    let tile = |item: &'static Item| {
        let gun = item
            .is_ammo()
            .then(|| have.gun(item.command == PISTOL_AMMO))
            .flatten();
        let mut owned = have.has_weapon(item.weapon);
        let mut price = Some(item.price);
        let mut least = item.price;
        match item.command {
            "vest" => owned = have.armor >= 100,
            "vesthelm" => {
                owned = have.armor >= 100 && have.helmet;
                // The server takes money only for the missing part.
                least = match (have.armor >= 100, have.helmet) {
                    (true, false) => 350,
                    (false, true) => 650,
                    _ => item.price,
                };
                price = Some(least);
            }
            "nvgs" => owned = have.night_vision,
            "defuser" => owned = have.defuser,
            "shield" => owned = have.shield,
            _ if item.is_ammo() => {
                price = None;
                least = 0;
                if let Some(gun) = gun {
                    let (reserve, most) = have.ammo[usize::from(gun.weapon)];
                    let (rounds, clip_price) = gun.clip;
                    let clips = most.saturating_sub(reserve).div_ceil(rounds);
                    owned = most > 0 && clips == 0;
                    if clips > 0 {
                        price = Some(i32::from(clips) * clip_price);
                        least = clip_price;
                    }
                }
            }
            _ => {}
        }
        let no_gun = item.is_ammo() && gun.is_none();
        let state = if no_gun || map_forbids(item.not_on_as[team], item.only_on_de, b.map_name) {
            State::Forbidden
        } else if b.money < least {
            State::TooExpensive
        } else {
            State::Ready
        };
        Tile {
            item,
            price,
            state,
            owned,
            gun: gun.map(|g| g.weapon),
        }
    };
    std::array::from_fn(|i| {
        let own = COLUMNS[i].items.iter().filter(|item| item.teams[team]);
        own.map(tile).collect()
    })
}

/// The selection. It belongs to one opening of the menu.
#[derive(Debug, Clone, Default)]
pub(super) struct BuyGrid {
    /// The page the server opened.
    page: Option<String>,
    column: Option<usize>,
    /// The arrows moved here.
    row: Option<usize>,
    /// Column and row of the item with its facts at the side.
    shown: (usize, usize),
    /// The text menu of the last picture, `None` before the first picture.
    text_menu: Option<Option<u64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    Nothing,
    Back,
    Send(&'static str),
}

impl BuyGrid {
    fn opened(page: &str) -> Self {
        let lower = page.to_ascii_lowercase();
        let column = [
            ("buyequipment", 0),
            ("buypistols", PISTOLS),
            ("buyshotguns", 2),
            ("buysubmachineguns", 2),
            ("buymachineguns", 2),
            ("buyrifles", 3),
        ]
        .into_iter()
        .find_map(|(name, column)| lower.contains(name).then_some(column));
        Self {
            page: Some(page.to_string()),
            column,
            row: None,
            shown: (column.unwrap_or(0), 0),
            text_menu: None,
        }
    }

    fn choose(&mut self, column: usize, row: Option<usize>) {
        self.column = Some(column);
        self.row = row;
        self.shown = (column, row.unwrap_or(0));
    }

    fn press(&mut self, key: Key, tiles: &Tiles) -> Press {
        let buy = |column: usize, row: usize| {
            tiles[column]
                .get(row)
                .filter(|tile| tile.state == State::Ready)
                .map(|tile| tile.item.command)
        };
        let digit = [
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
        ]
        .iter()
        .position(|k| *k == key);
        let (column, row) = (self.column.unwrap_or(0), self.row.unwrap_or(0));
        match (key, digit, self.column) {
            (_, Some(0), _) => return Press::Back,
            (_, Some(n), None) if n <= tiles.len() => self.choose(n - 1, None),
            (_, Some(n), Some(column)) if n <= tiles[column].len() => {
                self.shown = (column, n - 1);
                if let Some(command) = buy(column, n - 1) {
                    // The next number is a column again.
                    self.column = None;
                    self.row = None;
                    return Press::Send(command);
                }
            }
            (Key::A, _, None) => return Press::Send("autobuy"),
            (Key::R, _, None) => return Press::Send("rebuy"),
            (Key::Enter, _, Some(column)) => {
                if let Some(command) = self.row.and_then(|row| buy(column, row)) {
                    return Press::Send(command);
                }
            }
            // The first arrow only shows where it stands.
            (Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown, _, _)
                if self.row.is_none() =>
            {
                self.choose(column, Some(0));
            }
            (Key::ArrowLeft | Key::ArrowRight, _, _) => {
                let step = if key == Key::ArrowRight {
                    1
                } else {
                    tiles.len() - 1
                };
                let column = (column + step) % tiles.len();
                self.choose(column, Some(row.min(tiles[column].len() - 1)));
            }
            (Key::ArrowUp | Key::ArrowDown, _, _) => {
                let count = tiles[column].len();
                let step = if key == Key::ArrowDown { 1 } else { count - 1 };
                self.choose(column, Some((row + step) % count));
            }
            _ => {}
        }
        Press::Nothing
    }
}

/// Where everything stands. The original panels are 4:3; this one is wider for the five columns.
struct Layout {
    /// Pixels of a unit of a screen with 480 lines.
    unit: f32,
    panel: Rect,
    title: Rect,
    /// The gap under the title.
    line_y: f32,
    columns: [Rect; COLUMNS.len()],
    side: Rect,
}

impl Layout {
    const HEADER: f32 = 18.0;
    const TILE: f32 = 45.0;
    const PITCH: f32 = 48.0;
    const MOST_ROWS: usize = 7;

    fn new(screen: Rect) -> Self {
        let unit = (screen.height() / 480.0).max(1.0);
        let u = |v: f32| (v * unit).round();
        let width = (screen.width() - u(16.0)).min(u(800.0)).round();
        let height = u(56.0 + Self::HEADER + Self::PITCH * Self::MOST_ROWS as f32 + 10.0);
        let min = Pos2::new(
            (screen.center().x - width / 2.0).round(),
            (screen.center().y - height / 2.0).round(),
        );
        let panel = Rect::from_min_size(min, Vec2::new(width, height));
        let inner = panel.shrink2(Vec2::new(u(12.0), 0.0));
        let top = panel.top() + u(52.0);
        let body = Rect::from_min_max(
            Pos2::new(inner.left(), top),
            Pos2::new(inner.right(), panel.bottom() - u(12.0)),
        );
        let side = Rect::from_min_max(
            Pos2::new(body.right() - (width * 0.245).round(), body.top()),
            body.max,
        );
        let gap = u(6.0);
        let count = COLUMNS.len() as f32;
        let wide = ((side.left() - u(12.0) - body.left() - gap * (count - 1.0)) / count).floor();
        Self {
            unit,
            panel,
            title: Rect::from_min_max(
                Pos2::new(inner.left(), panel.top() + u(6.0)),
                Pos2::new(inner.right(), panel.top() + u(38.0)),
            ),
            line_y: panel.top() + u(43.0),
            columns: std::array::from_fn(|i| {
                Rect::from_min_size(
                    Pos2::new(body.left() + i as f32 * (wide + gap), body.top()),
                    Vec2::new(wide, body.height()),
                )
            }),
            side,
        }
    }

    fn u(&self, v: f32) -> f32 {
        (v * self.unit).round()
    }

    /// The size of names and facts. The fonts of high and of 4:3 screens are too wide for the tiles.
    fn small_text(&self) -> f32 {
        let wide = self.side.width() > 180.0 * self.unit;
        if self.unit < 2.0 && wide { 1.0 } else { 0.85 }
    }

    fn header(&self, column: usize) -> Rect {
        let at = self.columns[column];
        Rect::from_min_size(at.min, Vec2::new(at.width(), self.u(Self::HEADER - 4.0)))
    }

    fn tile(&self, column: usize, row: usize) -> Rect {
        let at = self.columns[column];
        let y = at.top() + self.u(Self::HEADER + Self::PITCH * row as f32);
        Rect::from_min_size(
            Pos2::new(at.left(), y),
            Vec2::new(at.width(), self.u(Self::TILE)),
        )
    }
}

/// The colours of `ClientScheme.res`.
struct Colors {
    text: Color32,
    dim: Color32,
    disabled: Color32,
    border: Color32,
    button: Color32,
    selection: Color32,
    box_fill: Color32,
}

impl Colors {
    fn new(runtime: &VguiRuntime) -> Self {
        let get = |key, fallback| scheme_color_or(&runtime.client_scheme, key, fallback);
        let rgba = Color32::from_rgba_unmultiplied;
        Self {
            text: get("ControlText", rgba(255, 176, 0, 255)),
            dim: get("DimListText", rgba(188, 112, 0, 255)),
            disabled: get("DisabledText1", rgba(80, 48, 0, 255)),
            border: get("BorderBright", rgba(188, 112, 0, 128)),
            button: get("ButtonBG", rgba(0, 0, 0, 64)),
            selection: get("SelectionBG", rgba(255, 176, 0, 100)),
            box_fill: get("WindowBG", rgba(0, 0, 0, 200)),
        }
    }
}

/// Text of the client scheme in one line.
struct Pen<'a> {
    ctx: &'a egui::Context,
    vfs: Option<&'a Vfs>,
    fonts: cs_assets::vgui_font::SchemeFontSet,
    screen_h: u32,
    small: f32,
}

impl Pen<'_> {
    fn width(&self, runtime: &mut VguiRuntime, font: &str, size: f32, text: &str) -> f32 {
        let atlas = &mut runtime.font_atlas;
        let (ctx, vfs, fonts) = (self.ctx, self.vfs, &self.fonts);
        atlas
            .measure_text_with_scale(ctx, vfs, fonts, "client", font, self.screen_h, text, size)
            .x
    }

    /// `size`, or less for a text that is too wide.
    fn fit(&self, runtime: &mut VguiRuntime, font: &str, size: f32, text: &str, width: f32) -> f32 {
        let mut size = size;
        while size > 0.5 && self.width(runtime, font, size, text) > width {
            size -= 0.05;
        }
        size
    }

    #[allow(clippy::too_many_arguments)]
    fn write(
        &self,
        runtime: &mut VguiRuntime,
        painter: &egui::Painter,
        font: &str,
        size: f32,
        at: Rect,
        align: TextAlignment,
        color: Color32,
        text: &str,
    ) {
        let size = self.fit(runtime, font, size, text, at.width());
        runtime.font_atlas.paint_text_with_scale(
            painter,
            self.ctx,
            self.vfs,
            &self.fonts,
            "client",
            font,
            self.screen_h,
            at,
            text,
            color,
            align,
            false,
            size,
        );
    }
}

/// A text of the game files without the key before it (`&2 CV-47`).
fn text_of(b: &BuyMenuRenderCtx<'_>, token: &str, fallback: &str) -> String {
    let text = b.loc.map_or(token, |loc| loc.resolve(token));
    if text.is_empty() || text.starts_with('#') {
        return fallback.to_string();
    }
    match text.strip_prefix('&').and_then(|t| t.split_once(' ')) {
        Some((key, name)) if key.chars().count() == 1 => name.to_string(),
        _ => text.to_string(),
    }
}

fn paint_check(painter: &egui::Painter, at: Rect, color: Color32) {
    let point = |x: f32, y: f32| at.min + at.size() * Vec2::new(x, y);
    let line = vec![point(0.1, 0.55), point(0.4, 0.85), point(0.9, 0.2)];
    let stroke = egui::Stroke::new((at.width() * 0.2).max(1.5), color);
    painter.add(egui::Shape::line(line, stroke));
}

/// The largest rectangle with the sides of `size` in the middle of `at`.
fn fit_picture(size: Vec2, at: Rect) -> Rect {
    let scale = (at.width() / size.x).min(at.height() / size.y);
    let size = (size * scale).round();
    Rect::from_min_size((at.center() - size / 2.0).round(), size)
}

impl BuyClassTeamMenuUi {
    /// The open menu: the grid for a buy menu when `grid` is given, else the original.
    pub fn show_styled(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        b: &BuyMenuRenderCtx<'_>,
        grid: Option<&BuyGridCtx<'_>>,
    ) -> Option<String> {
        let Some(grid) = grid.filter(|_| self.is_buy_menu()) else {
            return self.show(ctx, runtime, b);
        };
        let team = if b.is_ct { "CT" } else { "TERRORIST" };
        let Some(color) = grid.look.color.chosen(Some(team)) else {
            return self.show_grid(ctx, runtime, b, grid);
        };
        // The buttons and texts take their colours from the scheme, which the other menus share: it
        // has those of the HUD only while this one is drawn.
        let shades = Shades::of(color);
        let before = SCHEME_COLORS.map(|(key, amber, shade)| {
            let scheme = &mut runtime.client_scheme;
            let [r, g, b, _] = shade(&shades).to_array();
            let alpha = scheme.resolve_color(key).unwrap_or(amber)[3];
            let before = scheme.colors.insert(key.to_string(), [r, g, b, alpha]);
            (key, before)
        });
        let sent = self.show_grid(ctx, runtime, b, grid);
        for (key, amber) in before {
            let colors = &mut runtime.client_scheme.colors;
            match amber {
                Some(amber) => colors.insert(key.to_string(), amber),
                None => colors.remove(key),
            };
        }
        sent
    }

    /// `0` and Escape in the grid: back to the columns, and from there out of the menu.
    pub fn grid_step_back(&mut self) {
        self.follow_page();
        if self.grid.column.is_some() {
            self.grid.column = None;
            self.grid.row = None;
        } else {
            self.close();
        }
    }

    /// Another page of the server starts with its own column.
    fn follow_page(&mut self) {
        if self.grid.page != self.active_res
            && let Some(page) = &self.active_res
        {
            self.grid = BuyGrid::opened(page);
        }
    }

    fn show_grid(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        b: &BuyMenuRenderCtx<'_>,
        g: &BuyGridCtx<'_>,
    ) -> Option<String> {
        self.follow_page();
        // A menu of a plugin takes the place of this one, so its numbers buy nothing.
        let new_menu = |before| g.text_menu.is_some() && g.text_menu != before;
        if self.grid.text_menu.is_some_and(new_menu) {
            self.close();
            return None;
        }
        self.grid.text_menu = Some(g.text_menu);
        let tiles = tiles(b, &g.have);
        // A key that is held does not press again.
        let keys: Vec<Key> = ctx.input(|i| {
            let pressed = |e: &egui::Event| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    ..
                } => Some(*key),
                _ => None,
            };
            let events = i.events.iter().filter(|_| g.has_keys);
            events.filter_map(pressed).collect()
        });
        let mut sent = None;
        for key in keys {
            match self.grid.press(key, &tiles) {
                Press::Nothing => {}
                Press::Back => self.grid_step_back(),
                Press::Send(command) => sent = Some(command),
            }
            if sent.is_some() || !self.is_open() {
                break;
            }
        }
        if !self.is_open() {
            return None;
        }

        modal_backdrop(ctx, "cs16_vgui_buy_backdrop");
        let screen = ctx.content_rect();
        let layout = Layout::new(screen);
        let colors = Colors::new(runtime);
        let pen = Pen {
            ctx,
            vfs: b.vfs,
            fonts: runtime.client_scheme.fonts.clone(),
            screen_h: screen.height().round().max(480.0) as u32,
            small: layout.small_text(),
        };
        egui::Area::new(egui::Id::unique("cs16_vgui_buy_grid"))
            .fade_in(false)
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show_sized(ctx, screen.size(), |ui| {
                ui.set_min_size(screen.size());
                self.paint_title(ui, runtime, b, g, &layout, &pen);
                for (i, column) in tiles.iter().enumerate() {
                    if self.grid_header(ui, runtime, b, &layout, &colors, &pen, i) {
                        self.grid.choose(i, None);
                    }
                    for (row, tile) in column.iter().enumerate() {
                        let clicked =
                            self.grid_tile(ui, runtime, b, g, &layout, &colors, &pen, tile, i, row);
                        if clicked && sent.is_none() {
                            sent = Some(tile.item.command);
                        }
                    }
                }
                let (column, row) = self.grid.shown;
                if let Some(tile) = tiles[column].get(row) {
                    self.grid_facts(ui, runtime, b, &layout, &colors, &pen, tile);
                }
                match self.grid_buttons(ui, runtime, b, &layout, &pen) {
                    Press::Nothing => {}
                    Press::Back => self.close(),
                    Press::Send(command) => sent = sent.or(Some(command)),
                }
            });
        sent.map(str::to_string)
    }

    fn paint_title(
        &self,
        ui: &egui::Ui,
        runtime: &mut VguiRuntime,
        b: &BuyMenuRenderCtx<'_>,
        g: &BuyGridCtx<'_>,
        layout: &Layout,
        pen: &Pen<'_>,
    ) {
        let get = |runtime: &VguiRuntime, key, fallback| {
            scheme_color_or(&runtime.client_scheme, key, fallback)
        };
        let amber = Color32::from_rgb(255, 174, 0);
        let fill = get(runtime, "ViewportBG", Color32::from_black_alpha(200));
        let [red, green, blue, _] = fill.to_srgba_unmultiplied();
        let alpha = (g.look.background * 255.0).round() as u8;
        let fill = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
        let title = get(runtime, "TitleText", amber);
        let icon = get(runtime, "TitleIcon", amber);
        let painter = ui.painter();
        let gap = (layout.line_y, 1.0);
        let corner = layout.u(10.0);
        runtime.paint_round_fill(pen.ctx, painter, b.vfs, layout.panel, corner, fill, gap);

        let line = layout.title;
        let logo = Rect::from_min_size(line.min, Vec2::splat(line.height()));
        if let Some(tex) =
            runtime.ensure_scaled_texture(pen.ctx, b.vfs, "gfx/vgui/CS_logo", logo.size())
        {
            draw_vgui_image_panel(painter, logo, Some(&tex), icon);
        }
        // `Title` has one size for 480 lines.
        let size = layout.unit;
        let name = text_of(b, "#Cstrike_Buy_Menu", "Buy Menu");
        let mut left = line;
        left.min.x = logo.right() + layout.u(8.0);
        left.max.x = layout.columns[2].right();
        let west = TextAlignment::West;
        pen.write(runtime, painter, "Title", size, left, west, title, &name);

        let money = text_of(b, "#Cstrike_Current_Money", "YOU HAVE $%s1");
        let money = money.replace("%s1", &b.money.to_string());
        let mut right = line;
        right.min.x = layout.side.left();
        let east = TextAlignment::East;
        pen.write(runtime, painter, "Title", size, right, east, title, &money);
        if let Some(seconds) = g.time_left {
            let left = seconds.max(0.0).ceil() as u32;
            // The text of the game is `Buy time (minutes)`.
            let name = text_of(b, "#Cstrike_BuyTime", "Buy time");
            let name = name.split('(').next().unwrap_or_default().trim();
            let text = format!("{name}  {}:{:02}", left / 60, left % 60);
            let mut middle = line;
            middle.min.x = layout.columns[3].left();
            middle.max.x = layout.columns[4].right();
            pen.write(runtime, painter, "Title", size, middle, west, title, &text);
        }
    }

    /// The name of a column with its key. True when it was clicked.
    #[allow(clippy::too_many_arguments)]
    fn grid_header(
        &self,
        ui: &mut egui::Ui,
        runtime: &mut VguiRuntime,
        b: &BuyMenuRenderCtx<'_>,
        layout: &Layout,
        colors: &Colors,
        pen: &Pen<'_>,
        column: usize,
    ) -> bool {
        let at = layout.header(column);
        let id = ui.make_persistent_id(("buy_grid_column", column));
        let resp = ui.interact(at, id, egui::Sense::click());
        let chosen = self.grid.column == Some(column);
        if chosen || resp.hovered() {
            ui.painter().rect_filled(at, 0.0, colors.selection);
        }
        let under = Rect::from_min_max(Pos2::new(at.left(), at.bottom()), at.max + Vec2::DOWN);
        ui.painter().rect_filled(under, 0.0, colors.border);
        let Column { token, name, .. } = &COLUMNS[column];
        let text = format!("{} {}", column + 1, text_of(b, token, name));
        let color = if chosen || self.grid.column.is_none() {
            colors.text
        } else {
            colors.dim
        };
        let inside = at.shrink2(Vec2::new(layout.u(4.0), 0.0));
        let west = TextAlignment::West;
        pen.write(
            runtime,
            ui.painter(),
            "Default",
            1.0,
            inside,
            west,
            color,
            &text,
        );
        resp.clicked()
    }

    /// One item. True when it was clicked and can be bought.
    #[allow(clippy::too_many_arguments)]
    fn grid_tile(
        &mut self,
        ui: &mut egui::Ui,
        runtime: &mut VguiRuntime,
        b: &BuyMenuRenderCtx<'_>,
        g: &BuyGridCtx<'_>,
        layout: &Layout,
        colors: &Colors,
        pen: &Pen<'_>,
        tile: &Tile,
        column: usize,
        row: usize,
    ) -> bool {
        let at = layout.tile(column, row);
        let ready = tile.state == State::Ready;
        let sense = if ready {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let id = ui.make_persistent_id(("buy_grid_item", column, row));
        let resp = ui.interact(at, id, sense);
        // A mouse that rests does not take the facts from the keys.
        if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
            self.grid.shown = (column, row);
        }
        let chosen = self.grid.column == Some(column);
        let marked = chosen && self.grid.row == Some(row);
        let painter = ui.painter();
        let fill = if marked || (ready && resp.hovered()) {
            colors.selection
        } else {
            colors.button
        };
        painter.rect_filled(at, 0.0, fill);
        let border = if tile.owned {
            colors.text
        } else {
            colors.border
        };
        paint_button_border(painter, at, border);

        let (color, picture_tint) = match tile.state {
            State::Ready => (colors.text, 255),
            State::TooExpensive => (colors.dim.gamma_multiply(0.85), 130),
            // Many colours are as dark there as the marked ground.
            State::Forbidden if marked && g.look.color != HudColor::Original => {
                (colors.dim.gamma_multiply(0.85), 60)
            }
            State::Forbidden => (colors.disabled, 60),
        };
        let u = |v| layout.u(v);
        let inside = at.shrink2(Vec2::new(u(4.0), u(2.0)));
        let line_h = u(11.0);
        let top = Rect::from_min_size(inside.min, Vec2::new(inside.width(), line_h));
        let bottom = Rect::from_min_max(
            Pos2::new(inside.left(), inside.bottom() - line_h),
            inside.max,
        );
        let middle = Rect::from_min_max(top.left_bottom(), bottom.right_top());

        if let Some(gun) = tile.gun {
            let size = 24.0;
            let icon = fit_picture(Vec2::splat(size), middle);
            if let Some(sprites) = g.sprites {
                let tint = crate::ui::hud::hud_additive_color(color, color.a());
                sprites.draw_ammo_icon(painter, gun, icon.min, icon.width() / size, tint);
            }
        } else if !tile.item.is_ammo() {
            let space = [middle.width(), middle.height()].map(|v| v.floor().max(1.0) as usize);
            let key = format!("buy_icon:{}@{}x{}", tile.item.art, space[0], space[1]);
            let primary = matches!(column, SMGS | RIFLES);
            let icon = b.vfs.filter(|_| g.look.icons).and_then(|vfs| {
                runtime.ensure_made_texture(pen.ctx, &key, || {
                    icons::icon(vfs, tile.item, primary, space)
                })
            });
            if let Some(tex) = icon {
                let size = tex.size_vec2();
                let at = Rect::from_min_size((middle.center() - size / 2.0).round(), size);
                let tint = crate::ui::hud::hud_additive_color(color, color.a());
                draw_vgui_image_panel(painter, at, Some(&tex), tint);
            } else {
                // The pictures of the original menu, also for files without these icons.
                let path = format!("gfx/vgui/{}", tile.item.art);
                if let Some(tex) = runtime.ensure_texture(pen.ctx, b.vfs, &path) {
                    let at = fit_picture(tex.size_vec2(), middle);
                    let tint = Color32::from_white_alpha(picture_tint);
                    draw_vgui_image_panel(painter, at, Some(&tex), tint);
                }
            }
        }

        let number = if chosen {
            color
        } else {
            color.gamma_multiply(0.6)
        };
        let (west, east) = (TextAlignment::West, TextAlignment::East);
        let label = (row + 1).to_string();
        pen.write(runtime, painter, "Default", 1.0, top, west, number, &label);
        if tile.owned {
            let mark = Rect::from_center_size(
                Pos2::new(top.left() + u(17.0), top.center().y),
                Vec2::splat(u(8.0)),
            );
            paint_check(painter, mark, colors.text);
        }
        let (held, most) = g.have.ammo[usize::from(tile.item.weapon)];
        if tile.owned && tile.item.clip.0 == 0 && most > 1 {
            let mut count = top;
            count.min.x += u(24.0);
            let text = format!("{held}/{most}");
            pen.write(
                runtime, painter, "Default", pen.small, count, west, color, &text,
            );
        }
        if let Some(price) = tile.price {
            let text = format!("${price}");
            pen.write(runtime, painter, "Default", 1.0, top, east, color, &text);
        }
        let name = text_of(b, tile.item.token, tile.item.name);
        pen.write(
            runtime,
            painter,
            "DefaultSmall",
            pen.small,
            bottom,
            west,
            color,
            &name,
        );
        ready && resp.clicked()
    }

    /// The picture and the facts of `classes/<item>.res`, as the original menu shows them.
    #[allow(clippy::too_many_arguments)]
    fn grid_facts(
        &mut self,
        ui: &egui::Ui,
        runtime: &mut VguiRuntime,
        b: &BuyMenuRenderCtx<'_>,
        layout: &Layout,
        colors: &Colors,
        pen: &Pen<'_>,
        tile: &Tile,
    ) {
        let painter = ui.painter();
        let u = |v| layout.u(v);
        let side = layout.side;
        let frame = Rect::from_min_size(side.min, Vec2::new(side.width(), u(60.0)));
        painter.rect_filled(frame, 0.0, colors.box_fill);
        let panel = self.preview_panel(b.vfs, b.loc, tile.item.art);
        let picture = panel.as_ref().and_then(|p| p.image_path.clone());
        if !tile.item.is_ammo()
            && let Some(path) = picture
            && let Some(tex) = runtime.ensure_texture(pen.ctx, b.vfs, &path)
        {
            let at = fit_picture(tex.size_vec2(), frame.shrink(u(3.0)));
            draw_vgui_image_panel(painter, at, Some(&tex), Color32::WHITE);
        }
        paint_button_border(painter, frame, colors.border);

        let name = match tile.item.command {
            PRIMARY_AMMO => text_of(b, "#Cstrike_PrimaryammoLabel", tile.item.name),
            PISTOL_AMMO => text_of(b, "#Cstrike_SecammoLabel", tile.item.name),
            _ => text_of(b, tile.item.token, tile.item.name),
        };
        let heading = Rect::from_min_size(
            Pos2::new(side.left(), frame.bottom() + u(6.0)),
            Vec2::new(side.width(), u(16.0)),
        );
        let west = TextAlignment::West;
        pen.write(
            runtime,
            painter,
            "Default",
            1.0,
            heading,
            west,
            colors.text,
            &name,
        );

        let Some(panel) = panel else { return };
        // The facts of the original start under a picture of 80 units and are 290 wide.
        let first = panel.labels.iter().map(|l| l.y).fold(f32::MAX, f32::min);
        let squeeze = side.width() / 290.0;
        let color = scheme_color_or(
            &runtime.client_scheme,
            "LabelDimText",
            Color32::from_rgba_unmultiplied(255, 176, 0, 200),
        );
        let limit = self::button_rects(layout)[0].top();
        for label in &panel.labels {
            let left = side.left() + (label.x * squeeze * 0.9).round();
            // The right column may use the space that is left there.
            let last = panel.labels.iter().all(|l| l.x <= label.x);
            let width = if last {
                side.right() - left
            } else {
                (label.w * squeeze).round().min(side.right() - left)
            };
            let mut y = heading.bottom() + u(2.0 + label.y - first);
            let lines = wrap_preview_lines(
                &mut runtime.font_atlas,
                pen.ctx,
                b.vfs,
                &pen.fonts,
                "DefaultSmall",
                pen.screen_h,
                &label.text,
                // A word that is a little too long makes the line smaller, not another line.
                width / pen.small * 1.06,
            );
            for line in &lines {
                let at = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, u(12.0)));
                if at.bottom() > limit {
                    break;
                }
                pen.write(
                    runtime,
                    painter,
                    "DefaultSmall",
                    pen.small,
                    at,
                    west,
                    color,
                    line,
                );
                y += u(11.0);
            }
        }
    }

    fn grid_buttons(
        &self,
        ui: &mut egui::Ui,
        runtime: &mut VguiRuntime,
        b: &BuyMenuRenderCtx<'_>,
        layout: &Layout,
        pen: &Pen<'_>,
    ) -> Press {
        let buttons = [
            (
                "A",
                "#Cstrike_BuyMenuAutobuy",
                "AUTO-BUY",
                Press::Send("autobuy"),
            ),
            (
                "R",
                "#Cstrike_BuyMenuRebuy",
                "RE-BUY PREVIOUS",
                Press::Send("rebuy"),
            ),
            ("0", "#Cstrike_Cancel", "CANCEL", Press::Back),
        ];
        let mut out = Press::Nothing;
        for ((key, token, name, press), at) in buttons.into_iter().zip(button_rects(layout)) {
            let label = format!("{key} {}", text_of(b, token, name));
            let clicked = runtime
                .draw_client_button_styled(
                    ui,
                    pen.ctx,
                    b.vfs,
                    token,
                    at,
                    &label,
                    false,
                    true,
                    false,
                    false,
                    "Default",
                    TextAlignment::West,
                    pen.screen_h,
                    panel_button_text_inset(pen.screen_h),
                )
                .clicked();
            if clicked {
                out = press;
            }
        }
        out
    }
}

/// The three buttons at the foot of the side.
fn button_rects(layout: &Layout) -> [Rect; 3] {
    let (height, pitch) = (layout.u(20.0), layout.u(26.0));
    // The last one ends with the tiles of a full column.
    let bottom = layout.tile(0, Layout::MOST_ROWS - 1).bottom();
    std::array::from_fn(|i| {
        let y = bottom - height - (2 - i) as f32 * pitch;
        Rect::from_min_size(
            Pos2::new(layout.side.left(), y),
            Vec2::new(layout.side.width(), height),
        )
    })
}

#[cfg(test)]
mod tests;
